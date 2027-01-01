use std::rc::Rc;

use repose_core::prelude::*;
use repose_core::signal::signal;
use repose_material::material3::{
    Button, ButtonConfig, ListItem, ListItemConfig, OutlinedTextField, OutlinedTextFieldConfig,
};
use repose_ui::*;

use crate::screens::layout::{rows, scrolling, toolbar};
use crate::store::{Command, Store};

pub fn protocol_screen(store: Rc<Store>) -> View {
    let chats = store.sdk_chats.get();
    let active_chat = store.sdk_active_chat.get();
    let messages = store.sdk_messages.get();
    let caps = store.sdk_capabilities.get();
    let draft = remember_with_key("protocol:draft", || signal(String::new()));

    let mut children = Vec::new();
    if chats.is_empty() {
        children.push(
            Text("No chats for this backend yet").modifier(Modifier::new().padding(Dp(16.0))),
        );
    }
    for chat in chats.iter() {
        let id = chat.id.clone();
        let click_store = store.clone();
        let click: Rc<dyn Fn()> = Rc::new(move || {
            click_store.sdk_active_chat.set(Some(id.clone()));
            let _ = click_store.commands.send(Command::SdkMessages {
                chat_id: id.clone(),
                before: None,
            });
        });
        children.push(ListItem(
            chat.name.clone(),
            chat.preview.as_ref().map(|preview| preview.body.clone()),
            None,
            None,
            None,
            Some(click),
            None,
            ListItemConfig::default(),
        ));
    }

    if let Some(chat_id) = active_chat {
        children.push(
            Text(format!("Messages · {chat_id}")).modifier(Modifier::new().padding(Dp(16.0))),
        );
        if messages.is_empty() {
            children.push(Text("No messages").modifier(Modifier::new().padding(Dp(16.0))));
        }
        for message in messages.iter() {
            children.push(ListItem(
                message
                    .sender_name
                    .clone()
                    .unwrap_or_else(|| message.sender.clone()),
                Some(message.body.clone()),
                None,
                None,
                None,
                None,
                None,
                ListItemConfig::default(),
            ));
        }
        let send_store = store.clone();
        let send_chat = chat_id.clone();
        let send_draft = draft.clone();
        let field_draft = draft.clone();
        let field = OutlinedTextField(
            Modifier::new().fill_max_width(),
            draft.get(),
            move |value| field_draft.set(value),
            OutlinedTextFieldConfig {
                label: Some("Message".to_owned()),
                single_line: true,
                ..Default::default()
            },
        );
        let send = Button(
            Modifier::new(),
            move || {
                let body = send_draft.get().trim().to_owned();
                if body.is_empty() {
                    return;
                }
                send_draft.set(String::new());
                let _ = send_store.commands.send(Command::SdkSend {
                    chat_id: send_chat.clone(),
                    body,
                });
            },
            ButtonConfig {
                enabled: !draft.get().trim().is_empty(),
                ..Default::default()
            },
            || Text("Send"),
        );
        children.push(
            Row(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(8.0)))
                .with_children(vec![field, send])
                .modifier(Modifier::new().padding(Dp(8.0))),
        );
    }

    let hint = format!(
        "Protocol session · edits={} reactions={} typing={}",
        caps.edits, caps.reactions, caps.typing
    );
    let bar = toolbar(&store, hint, Vec::new());
    Column(Modifier::new().fill_max_size())
        .child((bar, scrolling("protocol:chats", rows(children))))
}
