use std::rc::Rc;

use repose_core::{prelude::*, text::IdentityVisualTransformation};
use repose_material::{Icon, material3::*};
use repose_ui::*;
use sages_core::{ChangePasswordKind, ChangePasswordOutcome};

use crate::{l10n, request::Request, store::Store, symbols::Symbols};

fn field(
    label: &str,
    placeholder: Option<&str>,
    value: Signal<String>,
    error: Signal<Option<String>>,
    enabled: bool,
    focus: Option<&FocusRequester>,
    next: Option<Rc<FocusRequester>>,
) -> View {
    let visible = (*remember(|| signal(false))).clone();
    let revealed = enabled && visible.get();
    let mut modifier = Modifier::new().fill_max_width();
    if let Some(focus) = focus {
        modifier = modifier.focus_requester(focus.clone());
    }
    OutlinedSecureTextField(
        modifier,
        value.get(),
        move |text| {
            value.set(text);
            error.set(None);
        },
        OutlinedTextFieldConfig {
            label: Some(l10n::text(label)),
            keyboard_options: repose_core::KeyboardOptions {
                ime_action: if next.is_some() {
                    repose_core::ImeAction::Next
                } else {
                    repose_core::ImeAction::Done
                },
                ..repose_core::KeyboardOptions::SECURE_TEXT_FIELD
            },
            keyboard_actions: next.map(super::core::next_field),
            placeholder: placeholder.map(l10n::text),
            enabled,
            visual_transformation: revealed.then(|| Rc::new(IdentityVisualTransformation) as _),
            trailing_icon: Some(IconButton(
                Icon(if revealed {
                    Symbols::visibility_off
                } else {
                    Symbols::visibility
                }),
                move || visible.set(!visible.get()),
                IconButtonConfig {
                    enabled,
                    ..Default::default()
                },
            )),
            ..Default::default()
        },
    )
}

pub fn dialog(store: Rc<Store>, state: Rc<DialogState>) -> View {
    let request = remember(Request::<ChangePasswordOutcome>::new);
    let error = (*remember(|| signal(None::<String>))).clone();
    let current = (*remember(|| signal(String::new()))).clone();
    let replacement = (*remember(|| signal(String::new()))).clone();
    let confirmation = (*remember(|| signal(String::new()))).clone();
    let logout = (*remember(|| signal(true))).clone();
    if let Some(result) = request.take() {
        match result.as_deref() {
            Ok(outcome) if outcome.kind == ChangePasswordKind::Success => {
                state.dismiss();
                crate::app::show_snackbar(l10n::text("password_changed"));
            }
            Ok(outcome) => error.set(Some(outcome.message.clone().unwrap_or_else(|| {
                l10n::text(match outcome.kind {
                    ChangePasswordKind::WrongPassword => "password_is_incorrect",
                    ChangePasswordKind::Unsupported => "password_change_not_supported",
                    ChangePasswordKind::Rejected => "password_rejected_by_server",
                    _ => "password_change_failed",
                })
            }))),
            Err(_) => error.set(Some(l10n::text("password_change_failed"))),
        }
    }
    if !state.is_visible() {
        if error.peek().is_some() {
            error.set(None);
        }
        if !logout.peek() {
            logout.set(true);
        }
        if !current.peek().is_empty()
            || !replacement.peek().is_empty()
            || !confirmation.peek().is_empty()
        {
            current.set(String::new());
            replacement.set(String::new());
            confirmation.set(String::new());
        }
        return super::core::dismiss_dialog(state);
    }
    let new_password = replacement.get();
    let confirmed = confirmation.get();
    let active_user = store.active_user_id();
    let busy = request.pending();
    let too_short = !new_password.is_empty() && new_password.encode_utf16().count() < 8;
    let same_as_current = !new_password.is_empty() && new_password == current.get();
    let mismatch = !confirmed.is_empty() && new_password != confirmed;
    let can_submit = !busy
        && active_user.is_some()
        && !current.get().is_empty()
        && !new_password.is_empty()
        && new_password.encode_utf16().count() >= 8
        && new_password != current.get()
        && new_password == confirmed;
    let validation_text = |key: &str| {
        Text(l10n::text(key))
            .type_style(theme().typography.body_small)
            .color(theme().error)
    };
    let new_focus = remember(FocusRequester::new);
    let confirm_focus = remember(FocusRequester::new);
    let mut fields = vec![
        field(
            "current_password",
            Some("enter_current_password"),
            current.clone(),
            error.clone(),
            !busy,
            None,
            Some(new_focus.clone()),
        ),
        field(
            "new_password",
            Some("enter_new_password"),
            replacement.clone(),
            error.clone(),
            !busy,
            Some(&new_focus),
            Some(confirm_focus.clone()),
        ),
        field(
            "confirm_new_password",
            None,
            confirmation.clone(),
            error.clone(),
            !busy,
            Some(&confirm_focus),
            None,
        ),
    ];
    if too_short {
        fields.push(validation_text("password_too_short"));
    }
    if same_as_current {
        fields.push(validation_text("password_must_differ"));
    }
    if mismatch {
        fields.push(validation_text("passwords_do_not_match"));
    }
    fields.push(
        Row(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(8.0))).child((
            Checkbox(
                logout.get(),
                {
                    let logout = logout.clone();
                    move |checked| logout.set(checked)
                },
                CheckboxConfig {
                    enabled: !busy,
                    ..Default::default()
                },
            ),
            Text(l10n::text("sign_out_of_other_devices"))
                .type_style(theme().typography.body_medium),
        )),
    );
    if let Some(message) = error.get() {
        fields.push(
            Text(message)
                .type_style(theme().typography.body_small)
                .color(theme().error),
        );
    }
    let dismiss = state.clone();
    let height = repose_core::locals::get_window_container_height();
    AlertDialog(
        state,
        Text(l10n::text("change_password")),
        repose_ui::scroll::ScrollArea(
            Modifier::new()
                .fill_max_width()
                .max_height(Dp((height - 180.0).max(80.0))),
            repose_ui::scroll::remember_scroll_state("password-change"),
            Column(Modifier::new().fill_max_width().gap(Dp(8.0))).with_children(fields),
        ),
        Button(
            Modifier::new(),
            move || {
                if active_user.is_none() || !can_submit || request.pending() {
                    return;
                }
                let password = current.get();
                let next = replacement.get();
                let logout_devices = logout.get();
                error.set(None);
                request.start(&store, move |core| async move {
                    core.change_password(password, next, logout_devices)
                        .await
                        .map_err(|_| sages_core::FfiError::Msg("Could not change password".into()))
                });
            },
            ButtonConfig {
                enabled: can_submit,
                ..Default::default()
            },
            move || {
                if busy {
                    CircularWavyProgressIndicator(
                        None,
                        CircularWavyProgressIndicatorConfig {
                            size: Dp(18.0),
                            ..Default::default()
                        },
                    )
                } else {
                    Text(l10n::text("save"))
                }
            },
        ),
        Some(TextButton(
            Modifier::new(),
            move || dismiss.dismiss(),
            ButtonConfig {
                enabled: !busy,
                ..Default::default()
            },
            || Text(l10n::text("cancel")),
        )),
        AlertDialogConfig {
            icon: Some(Icon(Symbols::lock)),
            ..Default::default()
        },
    )
}
