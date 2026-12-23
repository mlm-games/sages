use std::rc::Rc;

use repose_core::TextAlign;
use repose_core::prelude::*;
use repose_material::material3::{
    Button, ButtonConfig, CircularWavyProgressIndicator, CircularWavyProgressIndicatorConfig,
    Dialog, DialogProperties, DialogState, OutlinedTextField, OutlinedTextFieldConfig, Surface,
    SurfaceConfig, TextButton,
};
use repose_ui::{Column, Text, TextStyle as _};

use crate::components::qr_code::qr_code_image;
use crate::store::{Command, QrPhase, Store};

pub fn cancel_qr(store: &Store) {
    let _ = store.commands.send(Command::CancelQrLogin);
    store.qr_phase.set(QrPhase::Idle);
    store.qr_matrix.set(None);
    store.qr_user_code.set(None);
    store.qr_check_code.set(String::new());
    store.busy.set(false);
}

fn submit_check_code(store: &Store) {
    let code = store.qr_check_code.get();
    if code.len() != 2 {
        return;
    }
    if let Ok(code) = code.parse::<u8>() {
        let _ = store.commands.send(Command::SubmitQrCheckCode { code });
    }
}

pub fn qr_login_dialog(store: Rc<Store>, state: Rc<DialogState>) -> View {
    let phase = store.qr_phase.get();
    let matrix = store.qr_matrix.get();
    let check_code = store.qr_check_code.get();
    let user_code = store.qr_user_code.get().unwrap_or_default();

    let dismiss: Rc<dyn Fn()> = {
        let store = store.clone();
        Rc::new(move || cancel_qr(&store))
    };

    let mut children: Vec<View> = vec![
        Text(crate::l10n::text("qr_login_title"))
            .type_style(theme().typography.headline_small)
            .font_weight(repose_core::FontWeight::SEMI_BOLD)
            .text_align(TextAlign::Center),
    ];

    match phase {
        QrPhase::Idle => {}
        QrPhase::Starting => {
            children.push(progress(48.0));
            children.push(
                Text(crate::l10n::text("qr_login_waiting"))
                    .type_style(theme().typography.body_medium)
                    .color(theme().on_surface_variant)
                    .text_align(TextAlign::Center),
            );
        }
        QrPhase::Ready => {
            if let Some(matrix) = matrix {
                children.push(qr_code_image(
                    matrix,
                    "QR code",
                    Modifier::new().fill_max_width(),
                ));
            }
            children.push(
                Text(crate::l10n::text("qr_login_instruction"))
                    .type_style(theme().typography.body_medium)
                    .color(theme().on_surface_variant)
                    .text_align(TextAlign::Center),
            );
        }
        QrPhase::Scanned => {
            children.push(
                Text(crate::l10n::text("qr_login_scanned_title"))
                    .type_style(theme().typography.title_medium)
                    .font_weight(repose_core::FontWeight::SEMI_BOLD),
            );
            children.push(
                Text(crate::l10n::text("qr_login_enter_code"))
                    .type_style(theme().typography.body_medium)
                    .color(theme().on_surface_variant)
                    .text_align(TextAlign::Center),
            );
            let code_store = store.clone();
            children.push(OutlinedTextField(
                Modifier::new().fill_max_width(),
                check_code,
                move |v| {
                    let filtered: String =
                        v.chars().filter(|c| c.is_ascii_digit()).take(2).collect();
                    code_store.qr_check_code.set(filtered);
                },
                OutlinedTextFieldConfig {
                    label: Some(crate::l10n::text("qr_login_code_label")),
                    single_line: true,
                    keyboard_options: repose_core::KeyboardOptions {
                        keyboard_type: repose_core::KeyboardType::Number,
                        ime_action: repose_core::ImeAction::Done,
                        ..repose_core::KeyboardOptions::DEFAULT
                    },
                    on_submit: Some({
                        let store = store.clone();
                        Rc::new(move |_| submit_check_code(&store))
                    }),
                    ..Default::default()
                },
            ));
            children.push(Button(
                Modifier::new().fill_max_width().height(Dp(48.0)),
                {
                    let store = store.clone();
                    move || submit_check_code(&store)
                },
                ButtonConfig {
                    enabled: store.qr_check_code.get().len() == 2,
                    ..Default::default()
                },
                || Text(crate::l10n::text("qr_login_link_device")),
            ));
        }
        QrPhase::WaitingForToken => {
            children.push(progress(40.0));
            children.push(
                Text(crate::l10n::text_with("qr_login_user_code", &[&user_code]))
                    .type_style(theme().typography.body_large)
                    .text_align(TextAlign::Center),
            );
        }
        QrPhase::SyncingSecrets => {
            children.push(progress(40.0));
            children.push(
                Text(crate::l10n::text("qr_login_syncing"))
                    .type_style(theme().typography.body_medium)
                    .color(theme().on_surface_variant)
                    .text_align(TextAlign::Center),
            );
        }
    }

    children.push(TextButton(
        Modifier::new(),
        {
            let store = store.clone();
            move || cancel_qr(&store)
        },
        ButtonConfig::default(),
        || Text(crate::l10n::text("cancel")),
    ));

    let content = Surface(
        SurfaceConfig {
            color: theme().surface,
            shape_radius: theme().shapes.extra_large,
            tonal_elevation: Dp(6.0),
            modifier: Modifier::new().fill_max_width().max_width(Dp(420.0)),
            ..Default::default()
        },
        || {
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding(Dp(24.0))
                    .gap(Dp(16.0))
                    .align_items(AlignItems::CENTER),
            )
            .with_children(children)
        },
    );

    Dialog(
        state,
        Modifier::new(),
        DialogProperties {
            on_dismiss_request: Some(dismiss),
            ..Default::default()
        },
        content,
    )
}

fn progress(size_dp: f32) -> View {
    CircularWavyProgressIndicator(
        None,
        CircularWavyProgressIndicatorConfig {
            size: Dp(size_dp),
            ..Default::default()
        },
    )
}
