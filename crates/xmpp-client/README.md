# xmpp-client

Protocol-agnostic XMPP client core for Rust, supporting both native and
`wasm32-unknown-unknown` targets.

## Transports

- Native: TCP 5222 with STARTTLS (`tokio-rustls`, system root certificates).
- Web: `web_sys::WebSocket` with the `xmpp` subprotocol (RFC 7395), endpoint
  discovered via XEP-0156 `host-meta` and defaulting to
  `wss://<domain>:5281/xmpp-websocket`.

`xmpp-rs`/`tokio-xmpp` is not used because `tokio-xmpp` has no WebSocket or
BOSH transport and cannot run in the browser. Stanza parsing uses `roxmltree`.

## Usage

```rust,no_run
use xmpp_client::{Client, Event, XmppConfig};

# async fn run() -> Result<(), xmpp_client::Error> {
let mut client = Client::connect(XmppConfig::new("user@example.org", "secret")).await?;
while let Some(event) = client.next_event().await {
    if let Event::Message(message) = event {
        println!("{}: {:?}", message.from, message.body);
    }
}
# Ok(())
# }
```

SASL PLAIN and SCRAM-SHA-256 (with server signature verification), resource
binding, roster, presence, MUC, typing, receipts, reactions and XEP-0203
delayed delivery are surfaced as `Event`s; outgoing stanzas are sent with
`Client::send` or `Client::sender`.

Licensed under MPL-2.0.
