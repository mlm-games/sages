use std::{cell::RefCell, rc::Rc};
use web_time::Duration;

use crossbeam_channel::Receiver;
use repose_core::{FontWeight, TextAlign, prelude::*};
use repose_material::material3::*;
use repose_ui::*;
use sages_core::{
    CoreClient, FfiError,
    qr_login::{QrGrantEvent, QrGrantSession},
};

use crate::{app::show_snackbar, l10n, request::Request, store::Store};

struct Grant {
    updates: Receiver<QrGrantEvent>,
    confirm: tokio::sync::mpsc::UnboundedSender<()>,
}

#[derive(Default)]
pub struct GrantDialog {
    open: RefCell<bool>,
    active: RefCell<Option<Rc<Grant>>>,
    phase: RefCell<Option<QrGrantEvent>>,
    request: RefCell<Rc<Request<Grant>>>,
}

impl GrantDialog {
    pub fn open(&self) {
        *self.open.borrow_mut() = true;
        repose_core::request_frame();
    }

    fn close(&self) {
        *self.open.borrow_mut() = false;
        self.reset();
    }

    fn reset(&self) {
        self.active.borrow_mut().take();
        self.phase.borrow_mut().take();
        *self.request.borrow_mut() = Rc::new(Request::new());
        repose_core::request_frame();
    }

    pub fn view(self: &Rc<Self>, store: &Rc<Store>) -> Option<View> {
        let state = remember_with_key("security:qr-grant-dialog", DialogState::new);
        if !*self.open.borrow() {
            super::core::dismiss_dialog(state);
            return None;
        }
        state.show();
        let request = self.request.borrow().clone();
        if let Some(result) = request.take() {
            match result {
                Ok(grant) => {
                    *self.active.borrow_mut() = Some(grant);
                }
                Err(message) => {
                    *self.phase.borrow_mut() = Some(QrGrantEvent::Error { message });
                }
            }
        }
        let grant = self.active.borrow().clone();
        if let Some(grant) = &grant {
            for update in grant.updates.try_iter() {
                *self.phase.borrow_mut() = Some(update);
            }
        }
        let mut items;
        let phase = self.phase.borrow().clone();
        let title = match phase {
            Some(QrGrantEvent::CheckCode { code }) => {
                items = vec![center(l10n::text_with(
                    "qr_grant_check_code",
                    &[&format!("{code:02}")],
                ))];
                "qr_link_device"
            }
            Some(QrGrantEvent::WaitingForAuth { verification_uri }) => {
                let open = move || {
                    if let Err(error) = crate::platform::open_url(&verification_uri) {
                        show_snackbar(error.to_string());
                    }
                };
                items = vec![action("qr_grant_open_browser", open)];
                if let Some(grant) = grant {
                    items.push(action("qr_grant_approved", move || {
                        let _ = grant.confirm.send(());
                    }));
                }
                "qr_grant_approve_title"
            }
            Some(QrGrantEvent::SyncingSecrets) => {
                items = waiting("qr_grant_syncing");
                "qr_link_device"
            }
            Some(QrGrantEvent::Done) => {
                items = vec![center(l10n::text("qr_grant_done_body"))];
                "qr_grant_done"
            }
            Some(QrGrantEvent::Error { message }) => {
                let reset = self.clone();
                items = vec![
                    center(message),
                    action("qr_scan_again", move || reset.reset()),
                ];
                "qr_grant_failed"
            }
            None if request.pending() || grant.is_some() => {
                items = waiting("qr_grant_waiting");
                "qr_link_device"
            }
            None => {
                let store = store.clone();
                let camera_request = request.clone();
                let camera_store = store.clone();
                items = vec![
                    center(l10n::text("qr_scan_hint")),
                    Button(
                        Modifier::new().fill_max_width().height(Dp(48.0)),
                        move || {
                            let request = camera_request.clone();
                            let store = camera_store.clone();
                            request.start(&store, move |core| async move {
                                #[cfg(not(target_family = "wasm"))]
                                let path = tokio::task::spawn_blocking(
                                    crate::components::camera_capture::capture_qr_frame,
                                )
                                .await
                                .map_err(|error| FfiError::Msg(error.to_string()))?
                                .map_err(FfiError::Msg)?;
                                #[cfg(target_family = "wasm")]
                                let path: crate::platform::PickedFile = {
                                    let _ = &core;
                                    return Err(FfiError::Msg(
                                        "Camera QR scanning is not available on the web."
                                            .to_string(),
                                    ));
                                };
                                start_grant(core, path).await
                            });
                        },
                        ButtonConfig {
                            content_padding: Some(ButtonDefaults::ICON_CONTENT_PADDING),
                            ..Default::default()
                        },
                        || {
                            Row(Modifier::new()
                                .gap(ButtonDefaults::ICON_SPACING)
                                .align_items(AlignItems::CENTER))
                            .child((
                                repose_material::Icon(crate::symbols::Symbols::photo_camera)
                                    .size(Sp(18.0)),
                                Text(l10n::text("qr_scan_camera")).single_line(),
                            ))
                        },
                    ),
                    action("qr_scan_choose_image", move || {
                        let (store, request) = (store.clone(), request.clone());
                        crate::platform::pick_file(
                            "Images".into(),
                            &["png", "jpg", "jpeg", "webp"],
                            move |path| request.start(&store, move |core| start_grant(core, path)),
                        );
                    }),
                ];
                "qr_scan_title"
            }
        };
        let close = self.clone();
        let dismiss = self.clone();
        let done = matches!(*self.phase.borrow(), Some(QrGrantEvent::Done));
        items.insert(
            0,
            center(l10n::text(title))
                .type_style(theme().typography.headline_small)
                .font_weight(FontWeight::SEMI_BOLD),
        );
        items.push(TextButton(
            Modifier::new(),
            move || close.close(),
            ButtonConfig::default(),
            move || Text(l10n::text(if done { "close" } else { "cancel" })),
        ));
        let body = Column(
            Modifier::new()
                .fill_max_width()
                .padding(Dp(24.0))
                .gap(Dp(16.0))
                .align_items(AlignItems::CENTER)
                .clip_rounded(Dp(24.0))
                .background(theme().surface),
        )
        .with_children(items);
        Some(Dialog(
            state,
            Modifier::new().max_width(Dp(420.0)),
            DialogProperties {
                on_dismiss_request: Some(Rc::new(move || dismiss.close())),
                ..Default::default()
            },
            body,
        ))
    }
}

async fn start_grant(
    core: std::sync::Arc<CoreClient>,
    path: crate::platform::PickedFile,
) -> Result<Grant, FfiError> {
    #[cfg(not(target_family = "wasm"))]
    let qr = tokio::task::spawn_blocking(move || sages_core::qr_login::decode_grant_image(&path))
        .await
        .map_err(|error| FfiError::Msg(error.to_string()))??;
    #[cfg(target_family = "wasm")]
    let qr = sages_core::qr_login::decode_grant_bytes(&path.bytes)?;
    let (events_tx, events_rx) = crossbeam_channel::unbounded();
    let (updates_tx, updates) = crossbeam_channel::unbounded();
    let (confirm, mut confirmations) = tokio::sync::mpsc::unbounded_channel();
    let session = QrGrantSession::start(core, qr, events_tx)?;
    crate::store::spawn_detached(async move {
        let mut confirmed = false;
        loop {
            tokio::select! {
                choice = confirmations.recv() => {
                    if choice.is_none() { break; }
                    if confirmed { continue; }
                    confirmed = true;
                    if let Err(error) = session.confirm().await {
                        let _ = updates_tx.send(QrGrantEvent::Error { message: error.to_string() });
                        crate::platform::wake_event_loop();
                        break;
                    }
                }
                _ = matrix_sdk::sleep::sleep(Duration::from_millis(50)) => {
                    let mut done = false;
                    for event in events_rx.try_iter() {
                        done = matches!(event, QrGrantEvent::Done | QrGrantEvent::Error { .. });
                        if updates_tx.send(event).is_err() { done = true; }
                        crate::platform::wake_event_loop();
                        if done { break; }
                    }
                    if done { break; }
                }
            }
        }
        session.cancel().await;
    });
    Ok(Grant { updates, confirm })
}

fn center(text: String) -> View {
    Text(text)
        .text_align(TextAlign::Center)
        .color(theme().on_surface)
}

fn action(label: &'static str, click: impl Fn() + 'static) -> View {
    OutlinedButton(
        Modifier::new().fill_max_width(),
        click,
        ButtonConfig::default(),
        move || Text(l10n::text(label)),
    )
}

fn waiting(label: &str) -> Vec<View> {
    vec![
        CircularProgressIndicator(None, Default::default()),
        center(l10n::text(label)),
    ]
}
