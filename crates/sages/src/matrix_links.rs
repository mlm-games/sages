use sages_protocol::ProtocolKind;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoomLink {
    pub target: String,
    pub event_id: Option<String>,
    pub via: Vec<String>,
    pub thread_id: Option<String>,
    pub join_call: bool,
    pub voice_only: bool,
    pub incoming: bool,
    pub account: Option<String>,
    pub protocol: Option<ProtocolKind>,
}

impl RoomLink {
    pub fn room(target: String) -> Self {
        Self {
            target,
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum MatrixLink {
    Room(RoomLink),
    User(String),
}

impl MatrixLink {
    pub fn account(&self) -> Option<&str> {
        match self {
            Self::Room(link) => link.account.as_deref(),
            Self::User(_) => None,
        }
    }
}

pub fn parse(raw: &str) -> Option<MatrixLink> {
    use ruma_common::matrix_uri::MatrixId;
    use ruma_common::{MatrixToUri, MatrixUri, OwnedEventId, OwnedRoomOrAliasId};

    if raw.starts_with("sages://") {
        let url = url::Url::parse(raw).ok()?;
        if url.host_str() != Some("room") {
            return None;
        }
        let mut target = None;
        let mut raw_target = None;
        let mut event_id = None;
        let mut via = Vec::new();
        let mut thread_id = None;
        let mut join_call = false;
        let mut voice_only = false;
        let mut incoming = false;
        let mut account = None;
        let mut protocol = None;
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "id" => {
                    raw_target = Some(value.into_owned());
                }
                "account" => account = Some(value.into_owned()),
                "protocol" => protocol = serde_json::from_str(value.as_ref()).ok(),
                "event" => event_id = OwnedEventId::try_from(value.as_ref()).ok(),
                "via" => via.push(value.into_owned()),
                "thread" => {
                    thread_id = OwnedEventId::try_from(value.as_ref())
                        .ok()
                        .map(|id| id.to_string())
                }
                "join_call" => join_call = value == "1",
                "voice_only" => voice_only = value == "1",
                "incoming" => incoming = value == "1",
                _ => {}
            }
        }
        let raw_target = raw_target?;
        if account.is_none() && protocol.is_none() {
            target = Some(
                OwnedRoomOrAliasId::try_from(raw_target.as_str())
                    .ok()?
                    .to_string(),
            );
        } else if protocol.as_ref().is_none_or(|p| *p == ProtocolKind::Matrix) {
            target = OwnedRoomOrAliasId::try_from(raw_target.as_str())
                .ok()
                .map(|id| id.to_string());
        }
        return Some(MatrixLink::Room(RoomLink {
            target: target.unwrap_or(raw_target),
            event_id: event_id.map(|id| id.to_string()),
            via,
            thread_id,
            join_call,
            voice_only,
            incoming,
            account,
            protocol,
        }));
    }

    let (id, via) = if let Ok(uri) = MatrixToUri::parse(raw) {
        (
            uri.id().clone(),
            uri.via().iter().map(ToString::to_string).collect(),
        )
    } else {
        let uri = MatrixUri::parse(raw).ok()?;
        (
            uri.id().clone(),
            uri.via().iter().map(ToString::to_string).collect(),
        )
    };
    let (target, event_id) = match id {
        MatrixId::User(user) => return Some(MatrixLink::User(user.to_string())),
        MatrixId::Room(room) => (room.to_string(), None),
        MatrixId::RoomAlias(alias) => (alias.to_string(), None),
        MatrixId::Event(room, event) => (room.to_string(), Some(event.to_string())),
        _ => return None,
    };
    Some(MatrixLink::Room(RoomLink {
        event_id,
        via,
        ..RoomLink::room(target)
    }))
}
