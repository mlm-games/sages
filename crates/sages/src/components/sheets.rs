use std::{cell::Cell, rc::Rc};

use repose_core::FontWeight;
use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::{
    AlertDialog, Button, ButtonConfig, Checkbox, CheckboxConfig, CircularWavyProgressIndicator,
    CircularWavyProgressIndicatorConfig, DialogState, HorizontalDivider, ListItem, ListItemConfig,
    ModalBottomSheet, OutlinedTextField, OutlinedTextFieldConfig, SheetState, Surface,
    SurfaceConfig, TextButton,
};
use repose_ui::scroll::{ScrollArea, remember_scroll_state};
use repose_ui::*;

use crate::components::core::{alert_config, dismiss_dialog, pad_hv, pad_v, row_clickable};
use crate::l10n;
use crate::store::{Command, DeclineInviteUi, Store};
use crate::symbols::Symbols;
use crate::theme;

pub fn sync_sheet_request(state: &SheetState, requested: bool, clear: impl FnOnce()) {
    let previous = remember_with_key(state.key("request"), || Cell::new(false));
    if previous.replace(requested) != requested {
        if requested {
            state.show();
        } else {
            state.dismiss();
        }
    } else if requested && !state.is_visible() {
        previous.set(false);
        clear();
    }
}

pub fn scroll_sheet_content(state: &SheetState, content: View) -> View {
    ScrollArea(
        Modifier::new().fill_max_width(),
        remember_scroll_state(state.key("scroll")),
        content,
    )
}

pub fn confirmation_dialog(
    state: Rc<DialogState>,
    title: String,
    message: String,
    confirm_text: String,
    is_destructive: bool,
    on_confirm: Rc<dyn Fn()>,
    on_dismiss: Rc<dyn Fn()>,
) -> View {
    let confirm = move || (*on_confirm)();
    let config = alert_config(on_dismiss.clone());
    AlertDialog(
        state,
        Text(title).font_weight(FontWeight::SEMI_BOLD),
        Text(message).type_style(theme().typography.body_medium),
        Button(
            Modifier::new(),
            confirm,
            ButtonConfig {
                container_color: if is_destructive {
                    Some(theme().error)
                } else {
                    None
                },
                content_color: if is_destructive {
                    Some(theme().on_error)
                } else {
                    None
                },
                ..Default::default()
            },
            || Text(confirm_text),
        ),
        Some(TextButton(
            Modifier::new(),
            move || on_dismiss(),
            ButtonConfig::default(),
            || Text(l10n::text("cancel")),
        )),
        config,
    )
}

pub fn open_decline_invite(store: &Store, room_id: String, room_name: String) {
    store.decline_invite.set(Some(DeclineInviteUi {
        room_id: room_id.clone(),
        room_name,
        inviter_name: None,
        is_loading: false,
    }));
    let _ = store.commands.send(Command::FetchRoomInviter { room_id });
}

pub fn submit_decline_invite(store: &Store, block_user: bool, report_room: bool, reason: String) {
    let Some(ui) = store.decline_invite.get() else {
        return;
    };
    if ui.is_loading {
        return;
    }
    store.decline_invite.set(Some(DeclineInviteUi {
        is_loading: true,
        ..ui.clone()
    }));
    let _ = store.commands.send(Command::DeclineInvite {
        room_id: ui.room_id,
        block_user,
        report_room,
        reason,
    });
}

pub fn decline_invite_dialog(store: Rc<Store>, state: Rc<DialogState>) -> View {
    let th = theme();
    let Some(ui) = store.decline_invite.get() else {
        return dismiss_dialog(state);
    };
    state.show();

    let block_user = remember_with_key(
        state.key(&format!("block:{}:{:?}", ui.room_id, ui.inviter_name)),
        || signal(ui.inviter_name.is_some()),
    );
    let report_room =
        remember_with_key(&format!("decline_report_{}", ui.room_id), || signal(false));
    let reason = remember_with_key(&format!("decline_reason_{}", ui.room_id), || {
        signal(String::new())
    });

    let block_checked = block_user.get();
    let report_checked = report_room.get();
    let reason_text = reason.get();

    let block_row: Option<View> = ui.inviter_name.clone().map(|inviter| {
        let toggle = block_user.clone();
        let icon = Icon(Symbols::block)
            .size(Sp(20.0))
            .color(th.on_surface_variant);
        Row(row_clickable(th.on_surface)
            .enabled(!ui.is_loading)
            .on_click(move || toggle.set(!block_checked))
            .padding_values(pad_v(Dp(2.0)))
            .fill_max_width()
            .gap(theme::spacing::SM)
            .align_items(AlignItems::CENTER))
        .child((
            Checkbox(
                block_checked,
                move |_| {
                    block_user.set(!block_checked);
                },
                CheckboxConfig {
                    enabled: !ui.is_loading,
                    ..Default::default()
                },
            ),
            icon,
            Text(l10n::text_with("block_user_named", &[&inviter]))
                .type_style(th.typography.body_medium)
                .font_weight(FontWeight::MEDIUM)
                .modifier(Modifier::new().flex_shrink(1.0).min_width(Dp(0.0))),
        ))
    });

    let report_row = {
        let toggle = report_room.clone();
        let icon = Icon(Symbols::flag)
            .size(Sp(20.0))
            .color(th.on_surface_variant);
        Row(row_clickable(th.on_surface)
            .enabled(!ui.is_loading)
            .on_click(move || toggle.set(!report_checked))
            .padding_values(pad_v(Dp(2.0)))
            .fill_max_width()
            .gap(theme::spacing::SM)
            .align_items(AlignItems::CENTER))
        .child((
            Checkbox(
                report_checked,
                move |_| report_room.set(!report_checked),
                CheckboxConfig {
                    enabled: !ui.is_loading,
                    ..Default::default()
                },
            ),
            icon,
            Text(l10n::text("report_this_room"))
                .type_style(th.typography.body_medium)
                .font_weight(FontWeight::MEDIUM)
                .modifier(Modifier::new().flex_shrink(1.0).min_width(Dp(0.0))),
        ))
    };

    let reason_field: Option<View> = report_checked.then({
        let reason = reason.clone();
        move || {
            OutlinedTextField(
                Modifier::new().fill_max_width(),
                reason_text.clone(),
                move |v| reason.set(v),
                OutlinedTextFieldConfig {
                    label: Some(l10n::text("reason_optional")),
                    single_line: false,
                    min_lines: 2,
                    max_lines: 4,
                    enabled: !ui.is_loading,
                    ..Default::default()
                },
            )
        }
    });

    let mut text_children: Vec<View> = vec![
        Text(format!(
            "{}{}{}?",
            l10n::text("decline_the_invite_to"),
            ui.room_name,
            ui.inviter_name
                .as_ref()
                .map(|n| format!(" from {n}"))
                .unwrap_or_default()
        ))
        .type_style(th.typography.body_medium),
    ];
    if let Some(block_row) = block_row {
        text_children.push(block_row);
    }
    text_children.push(report_row);
    if let Some(field) = reason_field {
        text_children.push(field);
    }
    let text = Column(Modifier::new().fill_max_width().gap(theme::spacing::MD))
        .with_children(text_children);

    let dialog_store = store.clone();
    let confirm = Button(
        Modifier::new(),
        move || {
            if dialog_store
                .decline_invite
                .get()
                .map(|d| d.is_loading)
                .unwrap_or(true)
            {
                return;
            }
            submit_decline_invite(&dialog_store, block_checked, report_checked, reason.get());
        },
        ButtonConfig {
            enabled: !ui.is_loading,
            container_color: Some(th.error),
            content_color: Some(th.on_error),
            ..Default::default()
        },
        {
            let is_loading = ui.is_loading;
            move || {
                if is_loading {
                    Row(Modifier::new()
                        .gap(theme::spacing::SM)
                        .align_items(AlignItems::CENTER))
                    .child((
                        CircularWavyProgressIndicator(
                            None,
                            CircularWavyProgressIndicatorConfig {
                                size: Dp(16.0),
                                modifier: Modifier::new().size(Dp(16.0), Dp(16.0)),
                                color: th.on_error,
                                ..Default::default()
                            },
                        ),
                        Text(l10n::text("decline")).color(th.on_error),
                    ))
                } else {
                    Text(l10n::text("decline"))
                }
            }
        },
    );

    let close: Rc<dyn Fn()> = Rc::new(move || {
        if store
            .decline_invite
            .get()
            .is_some_and(|invite| !invite.is_loading)
        {
            store.decline_invite.set(None);
        }
    });
    let config = alert_config(close.clone());
    let dismiss = TextButton(
        Modifier::new(),
        move || close(),
        ButtonConfig {
            enabled: !ui.is_loading,
            ..Default::default()
        },
        || Text(l10n::text("cancel")),
    );

    AlertDialog(
        state,
        Text(l10n::text("decline_invite")).font_weight(FontWeight::SEMI_BOLD),
        text,
        confirm,
        Some(dismiss),
        config,
    )
}

pub fn action_list_item(
    icon: repose_material::Symbol,
    label: String,
    description: Option<String>,
    on_click: Rc<dyn Fn()>,
    enabled: bool,
) -> View {
    let th = theme();
    let leading = Surface(
        SurfaceConfig {
            color: th.secondary_container,
            content_color: Some(th.on_secondary_container),
            shape_radius: th.shapes.small,
            modifier: Modifier::new().size(Dp(40.0), Dp(40.0)),
            ..Default::default()
        },
        || {
            Box(Modifier::new()
                .fill_max_size()
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(Icon(icon).size(Sp(24.0)).color(th.on_secondary_container))
        },
    );
    let row = ListItem(
        label,
        description,
        None,
        Some(leading),
        None,
        Some(on_click),
        None,
        ListItemConfig {
            modifier: if enabled {
                Modifier::new()
            } else {
                Modifier::new().alpha(0.5)
            },
            ..Default::default()
        },
    );
    row
}

pub fn room_actions_sheet(store: Rc<Store>, state: Rc<SheetState>) -> View {
    let th = theme();
    let snapshot = store.room_actions_sheet.get();
    let mut content_children: Vec<View> = Vec::new();

    if let Some((room_name, room_id)) = snapshot {
        let is_favourite = store
            .rooms
            .get()
            .iter()
            .find(|r| r.room_id == room_id)
            .map(|r| r.is_favourite)
            .unwrap_or(false);
        let is_low_priority = store
            .rooms
            .get()
            .iter()
            .find(|r| r.room_id == room_id)
            .map(|r| r.is_low_priority)
            .unwrap_or(false);
        let send_receipt = store.settings.get().send_read_receipts;

        content_children.push(Surface(
            SurfaceConfig {
                color: th.surface_variant,
                shape_radius: th.shapes.medium,
                modifier: Modifier::new()
                    .fill_max_width()
                    .padding_values(pad_hv(theme::spacing::LG, theme::spacing::SM)),
                ..Default::default()
            },
            {
                let room_id = room_id.clone();
                move || {
                    Column(Modifier::new().padding(theme::spacing::MD)).child((
                        Text(room_name).type_style(th.typography.title_medium),
                        Box(Modifier::new().height(theme::spacing::XS)),
                        Text(room_id)
                            .type_style(th.typography.body_small)
                            .color(th.on_surface_variant),
                    ))
                }
            },
        ));
        content_children.push(HorizontalDivider(
            repose_material::material3::DividerConfig {
                color: th.outline_variant,
                thickness: Dp(1.0),
                modifier: Modifier::new().padding_values(pad_hv(theme::spacing::LG, Dp::ZERO)),
            },
        ));

        let mut sheet_action = |icon: repose_material::Symbol, label: String, act: Rc<dyn Fn()>| {
            let store = store.clone();
            let on_click: Rc<dyn Fn()> = Rc::new(move || {
                store.room_actions_sheet.set(None);
                act();
            });
            content_children.push(ListItem(
                label,
                None,
                None,
                Some(Icon(icon).size(Sp(24.0))),
                None,
                Some(on_click),
                None,
                ListItemConfig::default(),
            ));
        };

        let mark_read_store = store.clone();
        let rid = room_id.clone();
        sheet_action(
            Symbols::bookmark,
            l10n::text("mark_read"),
            Rc::new(move || {
                let _ = mark_read_store.commands.send(Command::MarkRead {
                    room_id: rid.clone(),
                    thread_root: None,
                    send_public_receipt: send_receipt,
                    account: None,
                });
            }),
        );

        let fav_store = store.clone();
        let rid = room_id.clone();
        sheet_action(
            if is_favourite {
                Symbols::star_filled
            } else {
                Symbols::star
            },
            if is_favourite {
                l10n::text("remove_from_favorites")
            } else {
                l10n::text("add_to_favorites")
            },
            Rc::new(move || {
                let _ = fav_store.commands.send(Command::SetRoomFavourite {
                    room_id: rid.clone(),
                    value: !is_favourite,
                });
            }),
        );

        let low_store = store.clone();
        let rid = room_id.clone();
        sheet_action(
            if is_low_priority {
                Symbols::arrow_upward
            } else {
                Symbols::arrow_downward
            },
            if is_low_priority {
                l10n::text("remove_from_low_priority")
            } else {
                l10n::text("low_priority")
            },
            Rc::new(move || {
                let _ = low_store.commands.send(Command::SetRoomLowPriority {
                    room_id: rid.clone(),
                    value: !is_low_priority,
                });
            }),
        );

        let select_store = store.clone();
        let rid = room_id.clone();
        sheet_action(
            Symbols::checklist,
            l10n::text("select"),
            Rc::new(move || {
                select_store.start_room_selection(&rid);
            }),
        );
    }

    let sheet_content = Column(Modifier::new().fill_max_width().padding(theme::spacing::SM))
        .with_children(content_children);

    ModalBottomSheet(
        state.clone(),
        Modifier::new(),
        scroll_sheet_content(&state, sheet_content),
        repose_material::material3::BottomSheetConfig::default(),
    )
}
