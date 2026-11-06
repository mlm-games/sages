use std::rc::Rc;

use repose_core::prelude::*;
use repose_material::material3::{
    Button, ButtonConfig, IconButton, IconButtonConfig, TextField, TextFieldConfig, TopAppBar,
    TopAppBarConfig,
};
use repose_ui::*;
use repose_ui::lazy::LazyColumn;
use repose_ui::lazy_states::{LazyColumnConfig, LazyColumnState};

use mages_core::MessageEvent;

use crate::store::{Command, Screen, Store};

fn stable_u64(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut hasher);
    hasher.finish()
}

fn message_height(m: &MessageEvent) -> f32 {
    let chars = m.body.chars().count().max(1);
    let lines = chars.div_ceil(70) + 1;
    44.0 + lines as f32 * 20.0
}

fn message_row(m: MessageEvent) -> View {
    let sender = m
        .sender_display_name
        .clone()
        .unwrap_or_else(|| m.sender.clone());
    let body = if m.is_redacted {
        "(message deleted)".to_string()
    } else if let Some(att) = &m.attachment {
        format!(
            "[attachment] {}",
            att.file_name.as_deref().unwrap_or("file")
        )
    } else {
        m.body.clone()
    };

    Row(Modifier::new().fill_max_width().padding(Dp(2.0))).child((
        Column(Modifier::new().fill_max_width().padding(Dp(6.0)).gap(Dp(2.0))).child((
            Text(sender),
            Text(body),
        )),
    ))
}

pub fn timeline_screen(store: Rc<Store>) -> View {
    let title = store.active_room_name.get();
    let messages = store.messages.get();
    let back = store.clone();
    let send_store = store.clone();
    let field_change = store.clone();
    let field_submit = store.clone();
    let message_text = store.message_text.get();

    Column(Modifier::new().fill_max_size()).child((
        TopAppBar(
            Text(title),
            None,
            Some(
                IconButton(
                    Text("<"),
                    move || back.screen.set(Screen::Rooms),
                    IconButtonConfig::default(),
                )
            ),
            vec![],
            TopAppBarConfig {
                modifier: Modifier::new().fill_max_width(),
                ..Default::default()
            },
        ),
        LazyColumn(
            messages,
            message_height as fn(&MessageEvent) -> f32,
            |m: &MessageEvent| stable_u64(&m.item_id),
            move |m, _| message_row(m),
            LazyColumnConfig {
                state: remember_with_key("timeline-list", LazyColumnState::new),
                modifier: Modifier::new().fill_max_width().weight(1.0),
                ..Default::default()
            },
        ),
        Row(Modifier::new()
            .fill_max_width()
            .padding(Dp(8.0))
            .gap(Dp(8.0))
            .align_items(AlignItems::CENTER)).child((
            TextField(
                Modifier::new().weight(1.0),
                message_text,
                move |v| field_change.message_text.set(v),
                TextFieldConfig {
                    placeholder: Some("Message".into()),
                    single_line: true,
                    on_submit: Some({
                        Rc::new(move |_: String| {
                            let text = field_submit.message_text.get();
                            let body = text.trim().to_string();
                            if body.is_empty() {
                                return;
                            }
                            if let Some(room_id) = field_submit.active_room.get().clone() {
                                let _ = field_submit.commands.send(Command::SendMessage { room_id, body });
                                field_submit.message_text.set(String::new());
                            }
                        }) as Rc<dyn Fn(String)>
                    }),
                    ..Default::default()
                },
            ),
            Button(
                Modifier::new().height(Dp(48.0)),
                move || {
                    let text = send_store.message_text.get();
                    let body = text.trim().to_string();
                    if body.is_empty() {
                        return;
                    }
                    if let Some(room_id) = send_store.active_room.get().clone() {
                        let _ = send_store.commands.send(Command::SendMessage { room_id, body });
                        send_store.message_text.set(String::new());
                    }
                },
                ButtonConfig::default(),
                || Text("Send"),
            ),
        )),
    ))
}
