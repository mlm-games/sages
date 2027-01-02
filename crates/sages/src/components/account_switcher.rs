use std::rc::Rc;

use repose_core::PaddingValues;
use repose_core::prelude::*;
use repose_material::Icon;
#[cfg(not(target_family = "wasm"))]
use repose_material::material3::Switch;
use repose_material::material3::{
    Button, ButtonConfig, DialogState, IconButton, IconButtonConfig, ListItem, ListItemConfig,
    ModalBottomSheet, OutlinedTextField, OutlinedTextFieldConfig, SheetState, Surface,
    SurfaceConfig,
};
use repose_ui::*;
use sages_protocol::ProtocolKind;
#[cfg(not(target_family = "wasm"))]
use sages_sdk::{IrcLoginOptions, IrcSasl, load_irc_options};

#[cfg(not(target_family = "wasm"))]
use crate::accounts;
use crate::components::sheets::confirmation_dialog;
use crate::l10n;
#[cfg(not(target_family = "wasm"))]
use crate::store::base_store_dir;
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

    #[cfg(not(target_family = "wasm"))]
    let irc_form_open = remember_with_key("irc_add_open", || signal(false));
    #[cfg(not(target_family = "wasm"))]
    let irc_edit_target = remember_with_key("irc_edit_target", || signal(None::<String>));
    #[cfg(not(target_family = "wasm"))]
    let irc_nick = remember_with_key("irc_add_nick", || signal(String::new()));
    #[cfg(not(target_family = "wasm"))]
    let irc_server = remember_with_key("irc_add_server", || signal("irc.libera.chat".to_owned()));
    #[cfg(not(target_family = "wasm"))]
    let irc_port = remember_with_key("irc_add_port", || signal("6697".to_owned()));
    #[cfg(not(target_family = "wasm"))]
    let irc_tls = remember_with_key("irc_add_tls", || signal(true));
    #[cfg(not(target_family = "wasm"))]
    let irc_sasl = remember_with_key("irc_add_sasl", || signal(0u8));
    #[cfg(not(target_family = "wasm"))]
    let irc_password = remember_with_key("irc_add_password", || signal(String::new()));
    #[cfg(not(target_family = "wasm"))]
    let irc_server_password =
        remember_with_key("irc_add_server_password", || signal(String::new()));
    #[cfg(not(target_family = "wasm"))]
    let irc_bouncer = remember_with_key("irc_add_bouncer", || signal(String::new()));
    #[cfg(not(target_family = "wasm"))]
    let irc_channels = remember_with_key("irc_add_channels", || signal(String::new()));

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

        let mut trailing: Vec<View> = Vec::with_capacity(3);
        if is_active {
            trailing.push(Icon(Symbols::check).size(Sp(24.0)).color(th.primary));
        }
        #[cfg(not(target_family = "wasm"))]
        if account.protocol == ProtocolKind::Irc {
            let edit_id = account.id.clone();
            let edit_target = irc_edit_target.clone();
            let form_open = irc_form_open.clone();
            let nick = irc_nick.clone();
            let server = irc_server.clone();
            let port = irc_port.clone();
            let tls = irc_tls.clone();
            let sasl = irc_sasl.clone();
            let password = irc_password.clone();
            let server_password = irc_server_password.clone();
            let bouncer = irc_bouncer.clone();
            let channels = irc_channels.clone();
            let edit_store = store.clone();
            trailing.push(IconButton(
                Icon(Symbols::edit).size(Sp(22.0)),
                move || {
                    let dir = accounts::account_store_dir(&base_store_dir(), &edit_id);
                    if let Some(options) = load_irc_options(&dir) {
                        nick.set(options.nickname);
                        server.set(options.server);
                        port.set(options.port.to_string());
                        tls.set(options.tls);
                        password.set(options.sasl_password.unwrap_or_default());
                        server_password.set(options.password.unwrap_or_default());
                        bouncer.set(options.bouncer.unwrap_or_default());
                        channels.set(options.channels.join(", "));
                        sasl.set(match options.sasl {
                            IrcSasl::Plain => 0,
                            IrcSasl::ScramSha256 => 1,
                            IrcSasl::External => 2,
                            IrcSasl::None => 3,
                        });
                    }
                    edit_store.sdk_login_error.set(None);
                    edit_target.set(Some(edit_id.clone()));
                    form_open.set(true);
                },
                IconButtonConfig::default(),
            ));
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
        let editing = irc_edit_target.get();
        let pending = store.sdk_login_pending.get();
        let error = store.sdk_login_error.get();
        let toggle_form = irc_form_open.clone();
        let toggle_edit = irc_edit_target.clone();
        let toggle_store = store.clone();
        let on_toggle: Rc<dyn Fn()> = Rc::new(move || {
            let open = !toggle_form.get();
            if open {
                toggle_edit.set(None);
                toggle_store.sdk_login_error.set(None);
            }
            toggle_form.set(open);
        });
        rows.push(ListItem(
            "Add IRC account".to_owned(),
            Some("nick@server:port".to_owned()),
            None,
            Some(Icon(Symbols::add).size(Sp(24.0))),
            None,
            Some(on_toggle),
            None,
            ListItemConfig::default(),
        ));
        if irc_form_open.get() {
            let nick_field = irc_nick.clone();
            let server_field = irc_server.clone();
            let port_field = irc_port.clone();
            let tls_switch = irc_tls.clone();
            let tls_cb = irc_tls.clone();
            let sasl_next = irc_sasl.clone();
            let sasl_label = irc_sasl.get();
            let password_field = irc_password.clone();
            let server_password_field = irc_server_password.clone();
            let bouncer_field = irc_bouncer.clone();
            let channels_field = irc_channels.clone();
            let submit_store = store.clone();
            let submit_account = irc_edit_target.clone();
            let submit_nick = irc_nick.clone();
            let submit_server = irc_server.clone();
            let submit_port = irc_port.clone();
            let submit_tls = irc_tls.clone();
            let submit_sasl = irc_sasl.clone();
            let submit_password = irc_password.clone();
            let submit_server_password = irc_server_password.clone();
            let submit_bouncer = irc_bouncer.clone();
            let submit_channels = irc_channels.clone();
            let port_valid = irc_port.get().trim().parse::<u16>().is_ok();
            let ready = !irc_nick.get().trim().is_empty()
                && !irc_server.get().trim().is_empty()
                && port_valid;
            let sasl_text = match sasl_label {
                0 => "SASL: PLAIN",
                1 => "SASL: SCRAM-SHA-256",
                2 => "SASL: EXTERNAL",
                _ => "SASL: NONE",
            };
            let button_text = if pending {
                "Connecting…"
            } else if editing.is_some() {
                "Save IRC account"
            } else {
                "Connect IRC"
            };
            let mut form: Vec<View> = Vec::new();
            if editing.is_some() {
                form.push(Text("Edit IRC account".to_owned()));
            }
            form.push(OutlinedTextField(
                Modifier::new().fill_max_width(),
                irc_nick.get(),
                move |value| nick_field.set(value),
                OutlinedTextFieldConfig {
                    label: Some("Nick".to_owned()),
                    single_line: true,
                    ..Default::default()
                },
            ));
            form.push(OutlinedTextField(
                Modifier::new().fill_max_width(),
                irc_server.get(),
                move |value| server_field.set(value),
                OutlinedTextFieldConfig {
                    label: Some("Server".to_owned()),
                    single_line: true,
                    ..Default::default()
                },
            ));
            form.push(OutlinedTextField(
                Modifier::new().fill_max_width(),
                irc_port.get(),
                move |value| port_field.set(value),
                OutlinedTextFieldConfig {
                    label: Some("Port".to_owned()),
                    single_line: true,
                    ..Default::default()
                },
            ));
            form.push(
                Row(Modifier::new()
                    .fill_max_width()
                    .align_items(AlignItems::CENTER)
                    .gap(theme::spacing::SM))
                .child((
                    Text("TLS".to_owned()),
                    Switch(tls_switch.clone(), move |checked| tls_cb.set(checked)),
                )),
            );
            form.push(Button(
                Modifier::new(),
                move || sasl_next.set((sasl_next.get() + 1) % 4),
                ButtonConfig::default(),
                move || Text(sasl_text),
            ));
            form.push(OutlinedTextField(
                Modifier::new().fill_max_width(),
                irc_password.get(),
                move |value| password_field.set(value),
                OutlinedTextFieldConfig {
                    label: Some("SASL password".to_owned()),
                    single_line: true,
                    ..Default::default()
                },
            ));
            form.push(OutlinedTextField(
                Modifier::new().fill_max_width(),
                irc_channels.get(),
                move |value| channels_field.set(value),
                OutlinedTextFieldConfig {
                    label: Some("Channels (comma separated)".to_owned()),
                    single_line: true,
                    ..Default::default()
                },
            ));
            form.push(OutlinedTextField(
                Modifier::new().fill_max_width(),
                irc_server_password.get(),
                move |value| server_password_field.set(value),
                OutlinedTextFieldConfig {
                    label: Some("Server password (optional)".to_owned()),
                    single_line: true,
                    ..Default::default()
                },
            ));
            form.push(OutlinedTextField(
                Modifier::new().fill_max_width(),
                irc_bouncer.get(),
                move |value| bouncer_field.set(value),
                OutlinedTextFieldConfig {
                    label: Some("Bouncer user/network (optional)".to_owned()),
                    single_line: true,
                    ..Default::default()
                },
            ));
            if let Some(message) = error {
                form.push(Text(message).color(theme().error));
            }
            form.push(Button(
                Modifier::new(),
                move || {
                    let nick_text = submit_nick.get().trim().to_owned();
                    let server_text = submit_server.get().trim().to_owned();
                    let Ok(port_value) = submit_port.get().trim().parse::<u16>() else {
                        submit_store
                            .sdk_login_error
                            .set(Some("Invalid port".to_owned()));
                        return;
                    };
                    if nick_text.is_empty() || server_text.is_empty() {
                        submit_store
                            .sdk_login_error
                            .set(Some("Nick and server are required".to_owned()));
                        return;
                    }
                    let sasl = match submit_sasl.get() {
                        0 => IrcSasl::Plain,
                        1 => IrcSasl::ScramSha256,
                        2 => IrcSasl::External,
                        _ => IrcSasl::None,
                    };
                    let optional = |value: String| {
                        let trimmed = value.trim().to_owned();
                        (!trimmed.is_empty()).then_some(trimmed)
                    };
                    let channels = submit_channels
                        .get()
                        .split([',', ' '])
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_owned)
                        .collect();
                    let options = IrcLoginOptions {
                        nickname: nick_text,
                        server: server_text,
                        port: port_value,
                        tls: submit_tls.get(),
                        password: optional(submit_server_password.get()),
                        sasl,
                        sasl_password: optional(submit_password.get()),
                        channels,
                        bouncer: optional(submit_bouncer.get()),
                    };
                    submit_store.sdk_login_error.set(None);
                    submit_store.sdk_login_pending.set(true);
                    let _ = submit_store.commands.send(Command::IrcLogin {
                        account_id: submit_account.get(),
                        options,
                    });
                },
                ButtonConfig {
                    enabled: ready && !pending,
                    ..Default::default()
                },
                move || Text(button_text),
            ));
            rows.push(
                Column(Modifier::new().fill_max_width().padding(Dp(16.0))).with_children(form),
            );
        }
    }

    {
        let form_open = remember_with_key("xmpp_add_open", || signal(false));
        let jid = remember_with_key("xmpp_add_jid", || signal(String::new()));
        let password = remember_with_key("xmpp_add_password", || signal(String::new()));

        let toggle_form = form_open.clone();
        let on_toggle: Rc<dyn Fn()> = Rc::new(move || toggle_form.set(!toggle_form.get()));
        rows.push(ListItem(
            "Add XMPP account".to_owned(),
            Some("user@domain".to_owned()),
            None,
            Some(Icon(Symbols::add).size(Sp(24.0))),
            None,
            Some(on_toggle),
            None,
            ListItemConfig::default(),
        ));
        if form_open.get() {
            let jid_field = jid.clone();
            let password_field = password.clone();
            let submit_store = store.clone();
            let submit_form = form_open.clone();
            let submit_jid = jid.clone();
            let submit_password = password.clone();
            let jid_ready = submit_jid.get().contains('@');
            rows.push(
                Column(Modifier::new().fill_max_width().padding(Dp(16.0))).with_children(vec![
                    OutlinedTextField(
                        Modifier::new().fill_max_width(),
                        jid.get(),
                        move |value| jid_field.set(value),
                        OutlinedTextFieldConfig {
                            label: Some("JID (user@domain)".to_owned()),
                            single_line: true,
                            ..Default::default()
                        },
                    ),
                    OutlinedTextField(
                        Modifier::new().fill_max_width(),
                        password.get(),
                        move |value| password_field.set(value),
                        OutlinedTextFieldConfig {
                            label: Some("Password".to_owned()),
                            single_line: true,
                            ..Default::default()
                        },
                    ),
                    Button(
                        Modifier::new(),
                        move || {
                            let jid_text = submit_jid.get().trim().to_owned();
                            if !jid_text.contains('@') {
                                return;
                            }
                            submit_form.set(false);
                            submit_store.account_switcher_open.set(false);
                            let _ = submit_store.commands.send(Command::SdkLogin {
                                protocol: ProtocolKind::Xmpp,
                                user: jid_text,
                                secret: submit_password.get(),
                            });
                        },
                        ButtonConfig {
                            enabled: jid_ready,
                            ..Default::default()
                        },
                        || Text("Connect XMPP"),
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
