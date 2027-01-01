# sages-chatmail

Chatmail / Delta Chat adapter for `sages_protocol::ChatBackend`. Persistence,
IMAP/SMTP live IO, Autocrypt/PGP encryption, receipts, edits, quotes, HTML and
reactions come from `deltachat-core-rust`.

## Capabilities

| Capability | Behavior |
| --- | --- |
| `encryption` | Autocrypt / PGP via Delta Chat |
| `edits`, `redaction` | In-place edits; `delete_msgs_ext` (delete-for-all for own encrypted messages, local/own-device delete otherwise) |
| `reactions`, `receipts`, `search`, `media_upload` | Native Delta Chat reactions, read receipts, SQLite full-text search, local file registration |
| `threads`, `typing`, `presence`, `spaces`, `calls`, `polls`, `location` | Not supported by Delta Chat |

`MediaTransfer::upload` registers a local file as `MediaRef::Local`; there is no
remote file host. `Recipients::create_chat` creates direct or group chats from
email addresses; `join` is unsupported because email has no invite links.

Register with `registry.register(sages_chatmail::factory())` (the crate stays
outside the root workspace so `deltachat`'s dependency constraints don't affect
default builds). `Credentials::Qr` provisions a transport with `add_transport_from_qr`;
`Credentials::Password` uses the deprecated `configure()` path for plain IMAP/SMTP
accounts.

## Verification

```
cargo test --manifest-path crates/sages-chatmail/Cargo.toml
```
