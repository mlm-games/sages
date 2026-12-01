use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::{
    Dialog, DialogProperties, DialogState, IconButton, IconButtonConfig,
};
use repose_ui::*;
use std::rc::Rc;

use crate::{
    l10n,
    store::{Command, Store},
    symbols::Symbols,
};

pub fn image_viewer(
    store: Rc<Store>,
    state: Rc<DialogState>,
    events: Vec<sages_core::MessageEvent>,
) -> View {
    let open = store.viewer_event_id.get();
    let images = events
        .into_iter()
        .filter(|event| {
            event
                .attachment
                .as_ref()
                .is_some_and(|attachment| attachment.kind == sages_core::AttachmentKind::Image)
        })
        .collect::<Vec<_>>();
    let index = open
        .as_ref()
        .and_then(|id| images.iter().position(|event| &event.item_id == id));
    let zoom = remember_with_key("viewer:zoom", || signal(1.0f32));
    let props = DialogProperties {
        on_dismiss_request: Some({
            let s = store.clone();
            Rc::new(move || s.viewer_event_id.set(None))
        }),
        ..Default::default()
    };
    let content = if let Some(index) = index {
        let event = images[index].clone();
        let handle = event.attachment.as_ref().and_then(|attachment| {
            store
                .attachment_image(attachment, 1024, false)
                .or_else(|| store.attachment_image(attachment, 512, true))
        });
        let (prev_store, next_store) = (store.clone(), store.clone());
        let prev = (index > 0).then(|| {
            let imgs = images.clone();
            Rc::new(move || {
                if let Some(e) = imgs.get(index - 1) {
                    prev_store.viewer_event_id.set(Some(e.item_id.clone()));
                }
            }) as Rc<dyn Fn()>
        });
        let next = (index + 1 < images.len()).then(|| {
            let imgs = images.clone();
            Rc::new(move || {
                if let Some(e) = imgs.get(index + 1) {
                    next_store.viewer_event_id.set(Some(e.item_id.clone()));
                }
            }) as Rc<dyn Fn()>
        });
        let scale = zoom.get();
        let img = match handle {
            Some(h) => {
                Image(Modifier::new().fill_max_size(), h).image_fit(repose_core::ImageFit::Contain)
            }
            None => Text("Loading…").size(Sp(14.0)),
        };
        let (share_store, download_store) = (store.clone(), store.clone());
        let ev = event.clone();
        Column(Modifier::new().fill_max_size().background(Color::BLACK)).child((
            Row(Modifier::new()
                .fill_max_width()
                .padding(Dp(8.0))
                .justify_content(JustifyContent::SPACE_BETWEEN))
            .child((
                IconButton(
                    Icon(Symbols::close).size(Sp(24.0)).color(Color::WHITE),
                    {
                        let s = store.clone();
                        move || s.viewer_event_id.set(None)
                    },
                    IconButtonConfig::default(),
                ),
                Row(Modifier::new().gap(Dp(4.0))).child((
                    IconButton(
                        Icon(Symbols::remove).size(Sp(24.0)).color(Color::WHITE),
                        {
                            let z = zoom.clone();
                            move || z.set((z.get() - 0.25).max(0.25))
                        },
                        IconButtonConfig::default(),
                    ),
                    Text(format!("{:.0}%", scale * 100.0)).color(Color::WHITE),
                    IconButton(
                        Icon(Symbols::add).size(Sp(24.0)).color(Color::WHITE),
                        {
                            let z = zoom.clone();
                            move || z.set((z.get() + 0.25).min(4.0))
                        },
                        IconButtonConfig::default(),
                    ),
                )),
                IconButton(
                    Icon(Symbols::share).size(Sp(24.0)).color(Color::WHITE),
                    move || {
                        if let Some(attachment) = &ev.attachment {
                            let _ = share_store.commands.send(Command::DownloadAttachment {
                                key: attachment.mxc_uri.clone(),
                                attachment: attachment.clone(),
                                destination: crate::store::AttachmentDownload::Reveal,
                            });
                        }
                    },
                    IconButtonConfig::default(),
                ),
            )),
            Box(Modifier::new().weight(1.0).fill_max_width()).child(
                ZStack(Modifier::new().fill_max_size().padding(Dp(12.0)))
                    .child(Box(Modifier::new().fill_max_size().scale(scale)).child(img)),
            ),
            Row(Modifier::new()
                .fill_max_width()
                .padding(Dp(12.0))
                .justify_content(JustifyContent::CENTER))
            .child((
                prev.map(|f| {
                    IconButton(
                        Icon(Symbols::arrow_back).size(Sp(24.0)).color(Color::WHITE),
                        move || f(),
                        IconButtonConfig::default(),
                    )
                })
                .unwrap_or(Box(Modifier::new().size(Dp(48.0), Dp(48.0)))),
                Text(format!("{}/{}", index + 1, images.len())).color(Color::WHITE),
                next.map(|f| {
                    IconButton(
                        Icon(Symbols::arrow_forward)
                            .size(Sp(24.0))
                            .color(Color::WHITE),
                        move || f(),
                        IconButtonConfig::default(),
                    )
                })
                .unwrap_or(Box(Modifier::new().size(Dp(48.0), Dp(48.0)))),
            )),
            Row(Modifier::new()
                .fill_max_width()
                .justify_content(JustifyContent::CENTER))
            .child(IconButton(
                Icon(Symbols::download).size(Sp(24.0)).color(Color::WHITE),
                move || {
                    if let Some(att) = &event.attachment {
                        let filename = att.file_name.as_deref().unwrap_or("image");
                        if let Some(path) =
                            rfd::FileDialog::new().set_file_name(filename).save_file()
                        {
                            let _ = download_store.commands.send(Command::DownloadAttachment {
                                key: att.mxc_uri.clone(),
                                attachment: att.clone(),
                                destination: crate::store::AttachmentDownload::Save(path),
                            });
                        }
                    }
                },
                IconButtonConfig::default(),
            )),
        ))
    } else {
        Box(Modifier::new())
    };
    Dialog(state, Modifier::new().fill_max_size(), props, content)
}
