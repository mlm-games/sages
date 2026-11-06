# Port manifest: mages_ffi → mages-core

The old app's Rust core (`/tmp/opencode/Mages/rust`, i.e. `mages_ffi`) is ~21k
lines but only ~13k are real client logic; the rest is UniFFI glue that the
rewrite deletes. Port path:

## Copy and adapt

| File (old) | New crate | Work |
|---|---|---|
| `core.rs` (5,557 LOC) | `mages-core/src/core.rs` | Strip 3 `cfg(not(wasm))`/`cfg(wasm)` pairs; keep desktop path. No uniffi attributes inside — ports nearly verbatim against matrix-sdk 0.19.0 |
| `observe.rs` (412) | `mages-core/src/observe.rs` | Strip `callback_interface` exports if any; feed `Channel` pump instead of per-call subscriptions |
| `verification_flow.rs` (401) | same | Verbatim |
| `qr_login.rs` (342) | same | Verbatim |
| `sections.rs` (291) | same | Verbatim |
| `auto_download.rs` (166) | same | Verbatim |
| `image_packs.rs` (1,284) | same | 1 uniffi ref to strip; port as-is |
| `desktop_location.rs` (354) | same | Keep `robius_location` dep (desktop geolocation, incl. Linux/macOS); drop uniffi callback-interface → Rust-side channel/observer trait |
| `types.rs` (1,540) | `mages-core/src/types.rs` | Strip `uniffi::{Record, Enum, Object, export}` derives; keep plain structs + serde where needed |
| `platform.rs` (542) | same | Keep `ensure_dir`, tracing init; drop uniffi enums |
| `android_tls.rs` (100) | same, `#[cfg(target_os = "android")]` | Needed for Android TLS quirks from day one of APK builds |
| `errors.rs` | same | Replace FfiError with thiserror enum |

## Delete (UniFFI / WASM glue)

- `lib.rs` — RT static, per-call `block_on`, `check_not_on_runtime`, export lists, wasm scaffolding. The app calls `CoreClient` directly on its own tokio runtime + channel pump (soredowe pattern).
- `macros.rs` (`delegate!`) — exports only; the UI calls the same inherent methods directly.
- `wasm_bridge.rs` (3,274 LOC) — web-target glue; port last, behind `wasm` cfg, for the WASM milestone.

## Dependencies (same as mages_ffi non-wasm)

matrix-sdk 0.19.0 / matrix-sdk-ui 0.19.0 / matrix-sdk-base 0.19.0 with
`e2e-encryption`, `sqlite`, `bundled-sqlite`, `sso-login`, `qrcode`,
`automatic-room-key-forwarding`, `experimental-search`, `experimental-widgets`,
`unstable-msc4426`, `rustls-aws-lc-rs` (drop `socks` unless used), tokio,
futures-util, crossbeam-channel (pump), tracing.

## Notes

- `SearchIndexStoreKind` + `LocalServerBuilder` are not(wasm)-only in the old
  config — keep for desktop.
- The old crate's `RT.block_on` FFI boundary disappears; nothing else changes
  semantically. Port is mechanical; failures are compiler-visible.
- Behavior parity is verified per-feature against the old app (QR login,
  image packs, auto-download rules, verification flows) — not by tests now,
  by side-by-side runs.
