# sages-xmpp

XMPP backend adapter for `sages_protocol::ChatBackend`, registered as
`ProtocolKind::Xmpp`. Built on the reusable, protocol-agnostic
[`xmpp-client`](../xmpp-client) crate (native TCP/STARTTLS and Web RFC 7395
WebSocket transport).

Implements one-to-one and MUC messaging, roster contacts, presence, typing,
receipts, reactions, MUC moderation, room join/leave and bounded persisted
history.

## Verification

```
cargo test -p sages-xmpp
```
