#[derive(Clone, Debug, PartialEq)]
pub struct RoomLink {
    pub target: String,
    pub event_id: Option<String>,
    pub via: Vec<String>,
}

impl RoomLink {
    pub fn room(target: String) -> Self {
        Self {
            target,
            event_id: None,
            via: Vec::new(),
        }
    }
}

#[cfg(target_os = "android")]
pub enum MatrixLink {
    Room(RoomLink),
    User(String),
}

#[cfg(target_os = "android")]
pub fn parse(raw: &str) -> Option<MatrixLink> {
    use ruma_common::matrix_uri::MatrixId;
    use ruma_common::{MatrixToUri, MatrixUri, OwnedEventId, OwnedRoomOrAliasId};

    if raw.starts_with("sages://") {
        let url = url::Url::parse(raw).ok()?;
        if url.host_str() != Some("room") {
            return None;
        }
        let mut target = None;
        let mut event_id = None;
        let mut via = Vec::new();
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "id" => target = OwnedRoomOrAliasId::try_from(value.as_ref()).ok(),
                "event" => event_id = OwnedEventId::try_from(value.as_ref()).ok(),
                "via" => via.push(value.into_owned()),
                _ => {}
            }
        }
        return Some(MatrixLink::Room(RoomLink {
            target: target?.to_string(),
            event_id: event_id.map(|id| id.to_string()),
            via,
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
        target,
        event_id,
        via,
    }))
}
