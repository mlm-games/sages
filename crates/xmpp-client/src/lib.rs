pub mod config;
pub mod event;
pub mod transport;
pub mod xml;

use base64::{Engine as Base64Engine, engine::general_purpose::STANDARD as BASE64};
use tokio::sync::mpsc;

pub use chat_transport::{Error, sasl};
pub use config::XmppConfig;
pub use event::{
    ChatState, Event, Message, MessageKind, Presence, PresenceKind, Reactions, RosterItem,
};
use transport::XmppTransport;

const NS_SASL: &str = "urn:ietf:params:xml:ns:xmpp-sasl";
const NS_BIND: &str = "urn:ietf:params:xml:ns:xmpp-bind";
const NS_SESSION: &str = "urn:ietf:params:xml:ns:xmpp-session";
const NS_ROSTER: &str = "jabber:iq:roster";
const NS_MUC_USER: &str = "http://jabber.org/protocol/muc#user";
const NS_CHATSTATES: &str = "http://jabber.org/protocol/chatstates";
const NS_RECEIPTS: &str = "urn:xmpp:receipts";
const NS_CHAT_MARKERS: &str = "urn:xmpp:chat-markers:0";
const NS_REACTIONS: &str = "urn:xmpp:reactions:0";
const NS_PING: &str = "urn:xmpp:ping";

pub struct Client {
    config: XmppConfig,
    outgoing: mpsc::UnboundedSender<String>,
    events: mpsc::UnboundedReceiver<Event>,
    full_jid: String,
}

impl Client {
    pub async fn connect(config: XmppConfig) -> Result<Self, Error> {
        let mut transport = transport::connect(&config).await?;
        let full_jid = handshake(&mut *transport, &config).await?;
        let (out_tx, out_rx) = mpsc::unbounded_channel::<String>();
        let (evt_tx, evt_rx) = mpsc::unbounded_channel::<Event>();
        let pump_task = pump(transport, out_tx.clone(), out_rx, evt_tx);
        #[cfg(not(target_family = "wasm"))]
        tokio::spawn(pump_task);
        #[cfg(target_family = "wasm")]
        wasm_bindgen_futures::spawn_local(pump_task);
        Ok(Self {
            config,
            outgoing: out_tx,
            events: evt_rx,
            full_jid,
        })
    }

    pub fn send(&self, xml: impl Into<String>) -> Result<(), Error> {
        self.outgoing.send(xml.into()).map_err(|_| Error::Closed)
    }

    pub fn sender(&self) -> mpsc::UnboundedSender<String> {
        self.outgoing.clone()
    }

    pub async fn next_event(&mut self) -> Option<Event> {
        self.events.recv().await
    }

    pub fn full_jid(&self) -> &str {
        &self.full_jid
    }

    pub fn config(&self) -> &XmppConfig {
        &self.config
    }
}

fn now_ms() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn child_text(node: roxmltree::Node<'_, '_>, name: &str) -> Option<String> {
    node.children()
        .find(|child| child.tag_name().name() == name)
        .and_then(|child| child.text())
        .map(str::to_owned)
}

fn child_texts(node: roxmltree::Node<'_, '_>, name: &str) -> Vec<String> {
    node.children()
        .filter(|child| child.tag_name().name() == name)
        .filter_map(|child| child.text().map(str::to_owned))
        .collect()
}

fn child_attr(node: roxmltree::Node<'_, '_>, name: &str, attr: &str) -> Option<String> {
    node.children()
        .find(|child| child.tag_name().name() == name)
        .and_then(|child| child.attribute(attr))
        .map(str::to_owned)
}

fn parse_timestamp(value: &str) -> Option<u64> {
    let date = value.get(0..10)?;
    let time = value.get(11..19)?;
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    let mut parts = time.split(':');
    let hour: i64 = parts.next()?.parse().ok()?;
    let minute: i64 = parts.next()?.parse().ok()?;
    let second: i64 = parts.next()?.parse().ok()?;
    let year = year - if month <= 2 { 1 } else { 0 };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let millis = value
        .get(20..23)
        .and_then(|fraction| fraction.parse::<u64>().ok())
        .unwrap_or(0);
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second;
    Some((seconds.max(0) as u64).saturating_mul(1000) + millis)
}

fn features_of(frame: &str) -> Option<String> {
    let wrapped = xml::wrap_frame(frame)?;
    let doc = roxmltree::Document::parse(&wrapped).ok()?;
    (doc.root_element().tag_name().name() == "features").then_some(wrapped)
}

fn mechanism_supported(features: &str, wanted: &str) -> bool {
    roxmltree::Document::parse(features).is_ok_and(|doc| {
        doc.descendants()
            .any(|node| node.tag_name().name() == "mechanism" && node.text() == Some(wanted))
    })
}

fn has_feature(features: &str, name: &str) -> bool {
    roxmltree::Document::parse(features)
        .is_ok_and(|doc| doc.descendants().any(|node| node.tag_name().name() == name))
}

async fn handshake(
    transport: &mut dyn XmppTransport,
    config: &XmppConfig,
) -> Result<String, Error> {
    let features = loop {
        let frame = transport.recv().await?;
        if let Some(features) = features_of(&frame) {
            break features;
        }
    };
    let algorithm = if mechanism_supported(&features, "SCRAM-SHA-256") {
        "SCRAM-SHA-256"
    } else if mechanism_supported(&features, "PLAIN") {
        "PLAIN"
    } else {
        return Err(Error::Auth("no supported XMPP SASL mechanism".to_owned()));
    };
    let mut scram = None;
    let initial = if algorithm == "SCRAM-SHA-256" {
        let (client, first) = sasl::ScramClient::new(&config.authcid(), &config.password);
        scram = Some(client);
        first
    } else {
        sasl::plain(&config.authcid(), &config.password)
    };
    transport
        .send(&format!(
            "<auth xmlns='{NS_SASL}' mechanism='{algorithm}'>{}</auth>",
            BASE64.encode(&initial)
        ))
        .await?;
    let success = loop {
        let frame = transport.recv().await?;
        let Some(wrapped) = xml::wrap_frame(&frame) else {
            continue;
        };
        let doc = roxmltree::Document::parse(&wrapped)
            .map_err(|error| Error::Invalid(format!("invalid SASL XML: {error}")))?;
        let root = doc.root_element();
        match root.tag_name().name() {
            "success" => break root.attribute("v").map(str::to_owned),
            "failure" => {
                return Err(Error::Auth(format!(
                    "XMPP SASL {algorithm} failed: {}",
                    root.children()
                        .find(|child| child.is_element())
                        .map(|child| child.tag_name().name())
                        .unwrap_or("unknown error")
                )));
            }
            "challenge" => {
                let payload = root.text().unwrap_or("").trim();
                let response = if let Some(client) = scram.as_mut() {
                    if payload == "+" || payload.is_empty() {
                        String::new()
                    } else {
                        let decoded = String::from_utf8(
                            BASE64
                                .decode(payload)
                                .map_err(|error| Error::Auth(error.to_string()))?,
                        )
                        .map_err(|error| Error::Auth(error.to_string()))?;
                        if decoded.starts_with("r=") {
                            client.server_first(payload).map_err(Error::Auth)?
                        } else {
                            client.verify_server_final(payload).map_err(Error::Auth)?;
                            String::new()
                        }
                    }
                } else {
                    return Err(Error::Auth("unexpected SASL challenge".to_owned()));
                };
                transport
                    .send(&format!(
                        "<response xmlns='{NS_SASL}'>{}</response>",
                        BASE64.encode(&response)
                    ))
                    .await?;
            }
            _ => {}
        }
    };
    if let (Some(signature), Some(client)) = (success, scram.as_ref()) {
        client
            .verify_server_final(&signature)
            .map_err(Error::Auth)?;
    }
    transport.restart(&config.domain()).await?;
    let features = loop {
        let frame = transport.recv().await?;
        if let Some(features) = features_of(&frame) {
            break features;
        }
    };
    let bind_id = "xmpp-client-bind";
    transport
        .send(&format!(
            "<iq type='set' id='{bind_id}'><bind xmlns='{NS_BIND}'><resource>{}</resource></bind></iq>",
            xml::escape(&config.resource)
        ))
        .await?;
    let bound_jid = loop {
        let frame = transport.recv().await?;
        let Some(wrapped) = xml::wrap_frame(&frame) else {
            continue;
        };
        let Ok(doc) = roxmltree::Document::parse(&wrapped) else {
            continue;
        };
        let root = doc.root_element();
        if root.tag_name().name() == "iq"
            && root.attribute("id") == Some(bind_id)
            && root.attribute("type") == Some("result")
        {
            break child_attr(root, "bind", "jid")
                .unwrap_or_else(|| format!("{}/{}", config.bare_jid(), config.resource));
        }
        if root.tag_name().name() == "iq" && root.attribute("type") == Some("error") {
            return Err(Error::Auth("XMPP resource binding failed".to_owned()));
        }
    };
    if has_feature(&features, "session") {
        transport
            .send(&format!(
                "<iq type='set' id='xmpp-client-session'><session xmlns='{NS_SESSION}'/></iq>"
            ))
            .await?;
    }
    transport.send("<presence/>").await?;
    transport
        .send("<iq type='get' id='xmpp-client-roster'><query xmlns='{NS_ROSTER}'/></iq>")
        .await?;
    Ok(bound_jid)
}

async fn pump(
    mut transport: Box<dyn XmppTransport>,
    outgoing: mpsc::UnboundedSender<String>,
    mut incoming: mpsc::UnboundedReceiver<String>,
    events: mpsc::UnboundedSender<Event>,
) {
    loop {
        tokio::select! {
            outbound = incoming.recv() => {
                match outbound {
                    Some(xml) => {
                        if transport.send(&xml).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                }
            }
            inbound = transport.recv() => {
                match inbound {
                    Ok(frame) => handle_frame(&frame, &events, &outgoing),
                    Err(error) => {
                        let _ = events.send(Event::Error(error.to_string()));
                        break;
                    }
                }
            }
        }
    }
    let _ = events.send(Event::Disconnected {
        reason: Some("XMPP stream closed".to_owned()),
    });
}

fn handle_frame(
    frame: &str,
    events: &mpsc::UnboundedSender<Event>,
    outgoing: &mpsc::UnboundedSender<String>,
) {
    let Some(wrapped) = xml::wrap_frame(frame) else {
        return;
    };
    let Ok(doc) = roxmltree::Document::parse(&wrapped) else {
        return;
    };
    let root = doc.root_element();
    match root.tag_name().name() {
        "message" => {
            if let Some(message) = parse_message(root) {
                let _ = events.send(Event::Message(message));
            }
        }
        "presence" => {
            if let Some(presence) = parse_presence(root) {
                let _ = events.send(Event::Presence(presence));
            }
        }
        "iq" => handle_iq(root, events, outgoing),
        "error" => {
            let _ = events.send(Event::Error(format!(
                "XMPP stream error: {}",
                root.children()
                    .find(|child| child.is_element())
                    .map(|child| child.tag_name().name())
                    .unwrap_or("unknown")
            )));
        }
        _ => {}
    }
}

fn parse_message(root: roxmltree::Node<'_, '_>) -> Option<Message> {
    let from = root.attribute("from")?.to_owned();
    let message_type = root.attribute("type").unwrap_or("normal");
    if message_type == "error" {
        return None;
    }
    let kind = match message_type {
        "chat" => MessageKind::Chat,
        "groupchat" => MessageKind::Groupchat,
        "headline" => MessageKind::Headline,
        _ => MessageKind::Normal,
    };
    let timestamp_ms = root
        .children()
        .find(|child| child.tag_name().name() == "delay" && child.attribute("stamp").is_some())
        .and_then(|child| child.attribute("stamp"))
        .and_then(parse_timestamp)
        .or_else(|| (!has_extensions(root)).then(now_ms));
    let reactions = root
        .children()
        .find(|child| {
            child.tag_name().name() == "reactions"
                && child.tag_name().namespace() == Some(NS_REACTIONS)
        })
        .and_then(|node| {
            Some(Reactions {
                id: node.attribute("id")?.to_owned(),
                keys: child_texts(node, "reaction"),
            })
        });
    let chat_state = root
        .children()
        .find(|child| {
            child.tag_name().namespace() == Some(NS_CHATSTATES)
                && matches!(
                    child.tag_name().name(),
                    "composing" | "paused" | "active" | "gone" | "inactive"
                )
        })
        .and_then(|node| match node.tag_name().name() {
            "composing" => Some(ChatState::Composing),
            "paused" => Some(ChatState::Paused),
            "active" => Some(ChatState::Active),
            "gone" => Some(ChatState::Gone),
            _ => Some(ChatState::Inactive),
        });
    let receipt = root
        .children()
        .find(|child| {
            child.tag_name().namespace() == Some(NS_RECEIPTS)
                && child.tag_name().name() == "receipt"
        })
        .and_then(|node| node.attribute("id").map(str::to_owned));
    let displayed = root
        .children()
        .find(|child| {
            child.tag_name().namespace() == Some(NS_CHAT_MARKERS)
                && child.tag_name().name() == "displayed"
        })
        .and_then(|node| node.attribute("id").map(str::to_owned));
    Some(Message {
        from,
        id: root.attribute("id").map(str::to_owned),
        kind,
        body: child_text(root, "body"),
        thread: child_text(root, "thread"),
        timestamp_ms,
        reactions,
        chat_state,
        receipt,
        displayed,
    })
}

fn has_extensions(root: roxmltree::Node<'_, '_>) -> bool {
    root.children()
        .any(|child| child.tag_name().namespace().is_some())
}

fn parse_presence(root: roxmltree::Node<'_, '_>) -> Option<Presence> {
    let from = root.attribute("from")?.to_owned();
    let kind = match root.attribute("type") {
        None | Some("available") => PresenceKind::Available,
        Some("unavailable") => PresenceKind::Unavailable,
        Some("subscribe") => PresenceKind::Subscribe,
        Some("subscribed") => PresenceKind::Subscribed,
        _ => PresenceKind::Error,
    };
    let muc = root
        .children()
        .any(|child| child.tag_name().namespace() == Some(NS_MUC_USER));
    let self_muc = muc
        && root.children().any(|child| {
            child.tag_name().name() == "status" && child.attribute("code") == Some("110")
        });
    Some(Presence {
        from,
        kind,
        show: child_text(root, "show"),
        status: child_text(root, "status"),
        muc,
        self_muc,
    })
}

fn handle_iq(
    root: roxmltree::Node<'_, '_>,
    events: &mpsc::UnboundedSender<Event>,
    outgoing: &mpsc::UnboundedSender<String>,
) {
    if root.attribute("type") == Some("get") {
        if let Some(id) = root.attribute("id")
            && root.children().any(|child| {
                child.tag_name().name() == "ping" && child.tag_name().namespace() == Some(NS_PING)
            })
        {
            let _ = outgoing.send(format!("<iq type='result' id='{}'/>", xml::escape(id)));
        }
        return;
    }
    let Some(query) = root.children().find(|child| {
        child.tag_name().name() == "query" && child.attribute("xmlns") == Some(NS_ROSTER)
    }) else {
        return;
    };
    let items = query
        .children()
        .filter(|child| child.tag_name().name() == "item")
        .filter_map(|item| {
            Some(RosterItem {
                jid: item.attribute("jid")?.to_owned(),
                name: item.attribute("name").map(str::to_owned),
                subscription: item.attribute("subscription").map(str::to_owned),
            })
        })
        .collect();
    let _ = events.send(Event::Roster(items));
}
