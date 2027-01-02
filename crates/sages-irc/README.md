# sages-irc

`sages-irc` implements a protocol backend, not a UI. The feature targets are
HexDroid's negotiated capability set (hexdroid.org/reference#ircv3) and the
 Halloy IRCv3 list (github.com/squidowl/halloy README). This table records what
is implemented, and at what effort.

## Easy / already implemented

| Feature | Reference | Implementation | Evidence |
| --- | --- | --- | --- |
| CAP LS 302 / REQ / ACK / NAK | both | `caps.rs`; `pump` handshake | live Libera TLS connect |
| CAP NEW / DEL | Halloy + HexDroid | `pump` CAP arms | unit tests |
| SASL PLAIN / EXTERNAL | both | `pump` AUTHENTICATE state machine | config tests |
| TLS (default 6697) | both | `irc` crate `tls-rust` | live connect |
| Auto-reconnect with capped backoff | HexDroid | `ChatBackend::connect` loop | config tests |
| Message tags / msgid dedup | both | `ingest_message` | unit tests |
| server-time | both | `parse_rfc3339` + ISO round trip | unit test |
| account-notify / away-notify / chghost | both | CAP list + pump presence | CAP test |
| extended-join / multi-prefix / userhost-in-names | both | CAP list | CAP test |
| echo-message + labeled-response | Halloy | `label` tag + `state.labels` dedup | send path |
| replies (`+reply`, `+draft/reply`) | both | `send` + `ingest_message` | unit + live |
| reactions (`+draft/react`) | both | `Reactions` trait + `ingest_tagmsg` | unit tests |
| typing (`+typing` TAGMSG) | both | `set_typing` + `ingest_tagmsg` | unit tests |
| read markers (MARKREAD / soju READ) | both | `mark_read` | unit tests |
| message-redaction (REDACT) | Halloy | `ChatBackend::redact` | compile/test |
| standard replies (FAIL/WARN/NOTE) | Halloy | `pump` Raw arm | compile/test |
| bot tag | Halloy | `ingest_message` profile status | unit tests |
| channel-context (`+draft/channel-context`) | Halloy | `send` PM path | compile/test |
| ISUPPORT (NETWORK, BOT, WHOX, CHATHISTORY, CLIENTTAGDENY, FILEHOST) | both | `isupport.rs` | 2 unit tests |
| chathistory request | both | `CHATHISTORY LATEST` / `AFTER` / `BEFORE`, `TimelineDiff::Prepend` on batch close, `IrcBackend::fetch_history` | `history.rs` test |
| metadata-2 | Halloy + HexDroid | CAP request | CAP test |
| setname / pre-away | HexDroid | `PresenceApi::set_status` | compile/test |
| monitor / extended-monitor | both | CAP request | CAP test |
| mod commands (KICK/BAN/MODE) | both | `Moderation` + slash commands | command tests |
| bouncer identity / server password | both | `config.rs` | config tests |
| persisted bounded history + pagination | both | `store.rs` 0600 atomic JSON snapshot, `messages(before, limit)` | round-trip test |
| multiline BATCH send/receive | both | `batch.rs`, `pump` BATCH arms | 2 unit tests |
| WHOX 354 profile enrichment | Halloy | `whox.rs`, `pump` 354 arm | 4 unit tests |
| metadata-2 SUB / LIST / SYNC value storage | Halloy + HexDroid | `metadata.rs`, `profile()` | 4 unit tests |
| SCRAM-SHA-256 SASL | Halloy + HexDroid | `sasl.rs`, `pump` AUTHENTICATE arm | 5 unit tests |
| webpush / UnifiedPush (`draft/webpush`, `soju.im/webpush`) | HexDroid | `vapid_key`, `webpush_register` / `webpush_unregister`, welcome auto-register, `ingest_push_line` | wire format |
| FILEHOST uploads (`soju.im/FILEHOST`) | HexDroid | `filehost.rs`, `MediaTransfer::upload` with HTTP Basic credentials and `Location` resolution | wire format |
| STS (`sts=` CAP value, `STS` ISUPPORT) | HexDroid | `sts.rs` policy store, TLS-only enforcement and immediate upgrade reconnect | wire format |
| `draft/extended-isupport` | HexDroid + Halloy | `ISUPPORT` sent on CAP ACK | CAP test |
| `monitor` / `extended-monitor` | both | `set_monitor_watchlist`, 730/731 presence, 732/733 list, 734 full | wire format |
| `invite-notify` (`INVITE`) | HexDroid | system timeline entry and buffer creation | wire format |
| `draft/channel-rename` (`RENAME`) | HexDroid | chat and history rekeyed in place | wire format |
| `draft/relaymsg` (`RELAYMSG`) | HexDroid | message attributed to the relayed nick | wire format |
| `oper` / `draft/oper` tag | HexDroid | oper profile status, WHOX oper flag | unit tests |
| `draft/ICON` / `ICON` | HexDroid | `isupport.icon_url()` | unit tests |
| `draft/account-registration` (`REGISTER` / `VERIFY`) | HexDroid + Halloy | `register_account`, `verify_account`, response arm | wire format |
| `draft/chathistory-targets` (`CHATHISTORY TARGETS`) | HexDroid | TARGETS on welcome, `MSGREFTYPES` guard, DM catch-up | wire format |
| `draft/event-playback` | HexDroid | history batch classification | unit tests |

## Remaining deferrals

| Feature | Reason |
| --- | --- |
| +AGM / +AGE / +OK message encryption | separate wire formats; would be opaque payloads in PRIVMSG |
| Android push routing from the UnifiedPush distributor | `crates/sages/src/background_push.rs` restores Matrix accounts only; this crate exposes `webpush_register`, `webpush_unregister`, `vapid_key` and `ingest_push_line` for the app layer to drive |

## Explicitly out of scope for parity

WebSocket transport (neither client has it), message *editing* (no IRCv3
capability exists), and `battlenet` (does not exist in either client).

## Verification commands

```
cargo test -p sages-irc                     # protocol helpers, persistence, factory
cargo test -p sages-backends --features irc # registry exposes ProtocolKind::Irc
```

Chat and message state is persisted to `irc-state-<id>.json` (0600, atomic
rename, 2000 messages per buffer). `fetch_history` requests `CHATHISTORY`
backfill/gap recovery when the capability is negotiated; historical lines are
emitted as a single `TimelineDiff::Prepend` when the batch closes and never
bump unread counts or previews.
