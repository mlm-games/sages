# IRC features: HexDroid + Halloy reference

`mages-irc` implements a protocol backend, not a UI. The feature targets are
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
| chathistory request | both | `CHATHISTORY LATEST` on join | CAP test |
| metadata-2 | Halloy + HexDroid | CAP request | CAP test |
| setname / pre-away | HexDroid | `PresenceApi::set_status` | compile/test |
| monitor / extended-monitor | both | CAP request | CAP test |
| mod commands (KICK/BAN/MODE) | both | `Moderation` + slash commands | command tests |
| bouncer identity / server password | both | `config.rs` | config tests |
| local bounded history + pagination | both | `messages(before, limit)` | compile/test |
| multiline BATCH send/receive | both | `batch.rs`, `pump` BATCH arms | 2 unit tests |
| WHOX 354 profile enrichment | Halloy | `whox.rs`, `pump` 354 arm | 4 unit tests |
| metadata-2 SUB / LIST / SYNC value storage | Halloy + HexDroid | `metadata.rs`, `profile()` | 4 unit tests |
| SCRAM-SHA-256 SASL | Halloy + HexDroid | `sasl.rs`, `pump` AUTHENTICATE arm | 5 unit tests |

## Remaining medium-effort deferrals

| Feature | Reason |
| --- | --- |
| FILEHOST uploads | needs an HTTP client and credential forwarding |
| webpush / UnifiedPush | Android-side distributor needed |
| +AGM / +AGE / +OK message encryption | separate wire formats; would be opaque payloads in PRIVMSG |

## Explicitly out of scope for parity

WebSocket transport (neither client has it), message *editing* (no IRCv3
capability exists), and `battlenet` (does not exist in either client).

## Verification commands

```
cargo test -p mages-irc          # 28 unit tests + live TLS test
cargo test -p mages-backends     # registry exposes ProtocolKind::Irc
cargo check -p mages             # workspace still builds
```
