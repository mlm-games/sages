use std::rc::Rc;

use repose_core::PaddingValues;
use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::{
    DialogState, IconButton, IconButtonConfig, ListItem, ListItemConfig, ModalBottomSheet,
    SheetState, Surface, SurfaceConfig,
};
use repose_ui::*;
use sages_protocol::ProtocolKind;
#[cfg(not(target_family = "wasm"))]
use sages_sdk::{IrcSasl, load_irc_options};

use crate::accounts;
use crate::components::sheets::confirmation_dialog;
use crate::l10n;
use crate::store::{Command, Route, Store, base_store_dir};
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
    let connect_protocol = remember_with_key("connect_protocol", || signal(0u8));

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
            let edit_protocol = connect_protocol.clone();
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
                    edit_protocol.set(1);
                    edit_store.adding_account.set(true);
                    edit_store.account_switcher_open.set(false);
                    edit_store.push_route(Route::Connect);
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
            Some(match &account.protocol {
                sages_protocol::ProtocolKind::Irc => "IRC".to_owned(),
                sages_protocol::ProtocolKind::Xmpp => "XMPP".to_owned(),
                sages_protocol::ProtocolKind::Chatmail => "Chatmail".to_owned(),
                sages_protocol::ProtocolKind::Nostr => "Nostr".to_owned(),
                sages_protocol::ProtocolKind::Matrix => "Matrix".to_owned(),
                sages_protocol::ProtocolKind::Other(name) => name.clone(),
            })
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
