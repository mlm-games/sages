# chat-transport

Shared low-level building blocks for Rust chat clients on native and
`wasm32-unknown-unknown` targets, with no dependency on any application's
protocol abstractions.

- `FramedTransport`: async frame send/receive; `native::TcpTransport` (line
  framing, optional `upgrade_tls` for STARTTLS, `recv_element` for XML
  elements) and `wasm::WsTransport` (one frame per WebSocket message with a
  caller-chosen subprotocol).
- `frame`: line and top-level XML element extractors from a streaming buffer.
- `Reconnect`: capped exponential backoff with jitter and a stop flag.
- `sasl`: SASL PLAIN and SCRAM-SHA-256 with server signature verification.
- `write_private`, `save_json`, `load_json`: 0600 private JSON persistence.

Licensed under MPL-2.0.
