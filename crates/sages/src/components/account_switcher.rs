use std::rc::Rc;

use repose_core::PaddingValues;
use repose_core::prelude::*;
use repose_material::Icon;
#[cfg(not(target_family = "wasm"))]
use repose_material::material3::{
    Button, ButtonConfig, OutlinedTextField, OutlinedTextFieldConfig,
};
use repose_material::material3::{
    DialogState, IconButton, IconButtonConfig, ListItem, ListItemConfig, ModalBottomSheet,
    SheetState, Surface, SurfaceConfig,
};
use repose_ui::*;
#[cfg(not(target_family = "wasm"))]
use sages_protocol::ProtocolKind;

use crate::components::sheets::confirmation_dialog;
use crate::l10n;
use crate::store::{Command, Route, Store};
use crate::symbols::Symbols;
use crate::theme;

pub fn account_switcher_sheet(store: Rc<Store>, state: Rc<SheetState>) -> View {
    let th = theme();
    let accounts = store.accounts.get();
    let active = store.active_account.get();
    let active_id = active.clone();

    let remove_target =
        remember_with_key("account_remove_target", || signal(None::<(String, String)>));
    let remove_dialog = remember_with_key("account_remove_dialog", DialogState::new);

    let target = remove_target.get();

    let title = Text(l10n::text("accounts"))
        .type_style(th.typography.title_large)
        .modifier(
            Modifier::new().padding_values(crate::components::core::pad_hv(
                theme::spacing::XL,
                theme::spacing::MD,
            )),
        );

    let mut rows: Vec<View> = Vec::with_capacity(accounts.len() + 1);
    for account in accounts.iter() {
        let is_active = active.as_deref() == Some(account.id.as_str());
        let leading = Surface(
            SurfaceConfig {
                color: if is_active {
                    th.primary_container
                } else {
                    th.surface_variant
                },
                content_color: Some(if is_active {
                    th.on_primary_container
                } else {
                    th.on_surface_variant
                }),
                shape_radius: th.shapes.medium,
                modifier: Modifier::new().size(Dp(40.0), Dp(40.0)),
                ..Default::default()
            },
            move || {
                Box(Modifier::new()
                    .fill_max_size()
                    .align_items(AlignItems::CENTER)
                    .justify_content(JustifyContent::CENTER))
                .child(Icon(Symbols::person).size(Sp(24.0)).color(if is_active {
                    th.on_primary_container
                } else {
                    th.on_surface_variant
                }))
            },
        );

        let mut trailing: Vec<View> = Vec::with_capacity(2);
        if is_active {
            trailing.push(Icon(Symbols::check).size(Sp(24.0)).color(th.primary));
        }
        let account_id = account.id.clone();
        let user_id = account.user_id.clone();
        let remove_target = remove_target.clone();
        trailing.push(IconButton(
            Icon(Symbols::logout).size(Sp(22.0)).color(th.error),
            move || {
                remove_target.set(Some((account_id.clone(), user_id.clone())));
            },
            IconButtonConfig::default(),
        ));

        let select_store = store.clone();
        let account_id = account.id.clone();
        let on_click: Rc<dyn Fn()> = Rc::new(move || {
            if is_active {
                return;
            }
            select_store.account_switcher_open.set(false);
            let _ = select_store.commands.send(Command::SwitchAccount {
                account_id: account_id.clone(),
                persist_default: true,
                route: None,
            });
        });
        let colors = if account.token_valid {
            ListItemConfig::default()
        } else {
            ListItemConfig {
                colors: repose_material::material3::ListItemColors {
                    supporting_color: th.error,
                    ..Default::default()
                },
                ..Default::default()
            }
        };
        let subtitle = if !account.token_valid {
            Some(l10n::text("session_expired_badge"))
        } else if account.protocol != sages_protocol::ProtocolKind::Matrix {
            Some(format!("{:?} backend", account.protocol))
        } else {
            None
        };
        rows.push(ListItem(
            account.user_id.clone(),
            subtitle,
            None,
            Some(leading),
            Some(
                Row(Modifier::new()
                    .align_items(AlignItems::CENTER)
                    .gap(theme::spacing::SM))
                .with_children(trailing),
            ),
            Some(on_click),
            None,
            colors,
        ));
    }

    let add_store = store.clone();
    let on_add: Rc<dyn Fn()> = Rc::new(move || {
        add_store.account_switcher_open.set(false);
        add_store.adding_account.set(true);
        add_store.push_route(Route::Connect);
        add_store.busy.set(false);
        add_store.status.set(None);
        add_store.reload_accounts();
        add_store.begin_probe();
    });
    rows.push(ListItem(
        l10n::text("add_account"),
        None,
        None,
        Some(Icon(Symbols::add).size(Sp(24.0))),
        None,
        Some(on_add),
        None,
        ListItemConfig::default(),
    ));

    #[cfg(not(target_family = "wasm"))]
    {
        let form_open = remember_with_key("irc_add_open", || signal(false));
        let nick = remember_with_key("irc_add_nick", || signal(String::new()));
        let server = remember_with_key("irc_add_server", || {
            signal("irc.libera.chat:6697".to_owned())
        });
        let password = remember_with_key("irc_add_password", || signal(String::new()));

        let toggle_form = form_open.clone();
        let on_toggle: Rc<dyn Fn()> = Rc::new(move || toggle_form.set(!toggle_form.get()));
        rows.push(ListItem(
            "Add IRC account".to_owned(),
            Some("nick@server[:port]".to_owned()),
            None,
            Some(Icon(Symbols::add).size(Sp(24.0))),
            None,
            Some(on_toggle),
            None,
            ListItemConfig::default(),
        ));
        if form_open.get() {
            let nick_field = nick.clone();
            let server_field = server.clone();
            let password_field = password.clone();
            let submit_store = store.clone();
            let submit_form = form_open.clone();
            let submit_nick = nick.clone();
            let submit_server = server.clone();
            let submit_password = password.clone();
            let nick_ready = !nick.get().trim().is_empty();
            let server_ready = !server.get().trim().is_empty();
            rows.push(
                Column(Modifier::new().fill_max_width().padding(Dp(16.0))).with_children(vec![
                    OutlinedTextField(
                        Modifier::new().fill_max_width(),
                        nick.get(),
                        move |value| nick_field.set(value),
                        OutlinedTextFieldConfig {
                            label: Some("Nick".to_owned()),
                            single_line: true,
                            ..Default::default()
                        },
                    ),
                    OutlinedTextField(
                        Modifier::new().fill_max_width(),
                        server.get(),
                        move |value| server_field.set(value),
                        OutlinedTextFieldConfig {
                            label: Some("Server".to_owned()),
                            single_line: true,
                            ..Default::default()
                        },
                    ),
                    OutlinedTextField(
                        Modifier::new().fill_max_width(),
                        password.get(),
                        move |value| password_field.set(value),
                        OutlinedTextFieldConfig {
                            label: Some("SASL password".to_owned()),
                            single_line: true,
                            ..Default::default()
                        },
                    ),
                    Button(
                        Modifier::new(),
                        move || {
                            let nick_text = submit_nick.get().trim().to_owned();
                            let server_text = submit_server.get().trim().to_owned();
                            if nick_text.is_empty() || server_text.is_empty() {
                                return;
                            }
                            submit_form.set(false);
                            submit_store.account_switcher_open.set(false);
                            let _ = submit_store.commands.send(Command::SdkLogin {
                                protocol: ProtocolKind::Irc,
                                user: format!("{nick_text}@{server_text}"),
                                secret: submit_password.get(),
                            });
                        },
                        ButtonConfig {
                            enabled: nick_ready && server_ready,
                            ..Default::default()
                        },
                        || Text("Connect IRC"),
                    ),
                ]),
            );
        }
    }

    let _ = active_id;
    let content = Column(
        Modifier::new()
            .fill_max_width()
            .padding_values(PaddingValues {
                left: Dp::ZERO,
                right: Dp::ZERO,
                top: Dp::ZERO,
                bottom: theme::spacing::XXL,
            }),
    )
    .with_children({
        let mut children = vec![title];
        children.extend(rows);
        children
    });

    let confirm_remove = target.as_ref().map(|(account_id, user_id)| {
        remove_dialog.show();
        let remove_store = store.clone();
        let target_clear = remove_target.clone();
        let dismiss_clear = remove_target.clone();
        let id = account_id.clone();
        confirmation_dialog(
            remove_dialog.clone(),
            l10n::text("remove_account"),
            l10n::text_with("log_out_from_device", &[user_id]),
            l10n::text("remove"),
            true,
            Rc::new(move || {
                let _ = remove_store.commands.send(Command::RemoveAccount {
                    account_id: id.clone(),
                });
                target_clear.set(None);
            }),
            Rc::new(move || {
                dismiss_clear.set(None);
            }),
        )
    });

    let sheet = ModalBottomSheet(
        state.clone(),
        Modifier::new(),
        super::sheets::scroll_sheet_content(&state, content),
        repose_material::material3::BottomSheetConfig::default(),
    );

    ZStack(Modifier::new()).child((
        sheet,
        confirm_remove.unwrap_or_else(|| super::core::dismiss_dialog(remove_dialog)),
    ))
}
