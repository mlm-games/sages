use std::rc::Rc;

use repose_core::prelude::*;
use repose_core::{FontWeight, TextAlign};
use repose_material::Icon;
use repose_material::material3::{
    Button, ButtonConfig, Card, CardConfig, CircularProgressIndicator,
    CircularProgressIndicatorConfig, DialogState, DividerConfig, HorizontalDivider, IconButton,
    IconButtonConfig, OutlinedButton, OutlinedSecureTextField, OutlinedTextField,
    OutlinedTextFieldConfig, SegmentConfig, SegmentedButton, SegmentedButtonConfig, Surface,
    SurfaceConfig, TextButton, TextFieldColors, TextFieldDefaults,
};
use repose_ui::scroll::{ScrollArea, remember_scroll_state};
use repose_ui::*;

use crate::components::qr_login_dialog::qr_login_dialog;
use crate::store::{Command, PasswordLoginKind, QrPhase, Store};
use crate::symbols::Symbols;

fn spacer(height_dp: f32) -> View {
    Box(Modifier::new().height(Dp(height_dp)))
}

fn try_password_login(store: &Store) {
    if store.busy.get() {
        return;
    }
    let hs = store.homeserver.get().trim().to_string();
    let user = store.username.get().trim().to_string();
    let pass = store.password.get();
    let kind = store.password_login_kind.get();
    let country = store.phone_country.get().trim().to_string();
    if hs.is_empty() || user.is_empty() || pass.is_empty() {
        return;
    }
    if kind == PasswordLoginKind::Phone && country.len() != 2 {
        return;
    }
    store.busy.set(true);
    store.status.set(None);
    let _ = store.commands.send(Command::LoginPassword {
        homeserver: hs,
        kind,
        identifier: user,
        country,
        password: pass,
    });
}

fn begin_busy_login(store: &Store) -> bool {
    if store.busy.get() {
        return false;
    }
    let hs = store.homeserver.get().trim().to_string();
    if hs.is_empty() {
        return false;
    }
    store.busy.set(true);
    store.status.set(None);
    true
}

fn login_sso(store: &Store) {
    if !begin_busy_login(store) {
        return;
    }
    store.sso_in_progress.set(true);
    let hs = store.homeserver.get().trim().to_string();
    let _ = store.commands.send(Command::LoginSso { homeserver: hs });
}

fn login_oauth(store: &Store) {
    if !begin_busy_login(store) {
        return;
    }
    store.oauth_in_progress.set(true);
    let hs = store.homeserver.get().trim().to_string();
    let _ = store.commands.send(Command::LoginOauth { homeserver: hs });
}

fn start_qr_login(store: &Store) {
    if !begin_busy_login(store) {
        return;
    }
    store.qr_phase.set(QrPhase::Starting);
    store.qr_matrix.set(None);
    store.qr_user_code.set(None);
    store.qr_check_code.set(String::new());
    let hs = store.homeserver.get().trim().to_string();
    let _ = store
        .commands
        .send(Command::StartQrLogin { homeserver: hs });
}

fn cancel_sso(store: &Store) {
    store.sso_in_progress.set(false);
    store.busy.set(false);
}

fn cancel_oauth(store: &Store) {
    store.oauth_in_progress.set(false);
    store.busy.set(false);
}

fn outlined_field_colors(theme_colors: TextFieldColors, primary: Color) -> TextFieldColors {
    let mut colors = theme_colors;
    colors.focused_leading_icon_color = primary;
    colors
}

fn primary_auth(oauth: bool, sso: bool) -> &'static str {
    if oauth {
        "oauth"
    } else if sso {
        "sso"
    } else {
        "password"
    }
}

pub fn connect_screen(store: Rc<Store>) -> View {
    let th = theme();
    let busy = store.busy.get();
    let error = store.status.get();
    let details = store.homeserver_details.get();
    let checking = store.checking_server.get();
    let sso_in_progress = store.sso_in_progress.get();
    let oauth_in_progress = store.oauth_in_progress.get();
    let qr_phase = store.qr_phase.get();
    let kind = store.password_login_kind.get();
    let show_password = store.show_password_login.get();
    let phone_country = store.phone_country.get();
    let adding_account = store.adding_account.get();

    let oauth_available = details.as_ref().is_some_and(|d| d.supports_oauth);
    let sso_available = details.as_ref().is_some_and(|d| d.supports_sso);
    let password_available = details.as_ref().is_some_and(|d| d.supports_password);
    let server_known = details.is_some();
    let qr_available = oauth_available;
    let primary = primary_auth(oauth_available, sso_available);

    let can_submit_password = !busy
        && !store.username.get().trim().is_empty()
        && !store.password.get().is_empty()
        && (kind != PasswordLoginKind::Phone || phone_country.trim().chars().count() == 2);

    let homeserver = store.homeserver.get();
    let username = store.username.get();
    let password = store.password.get();

    let field_colors = outlined_field_colors(TextFieldDefaults::colors(), th.primary);

    let (title, subtitle) = if sso_in_progress || oauth_in_progress {
        (
            crate::l10n::text("waiting_for_sso"),
            crate::l10n::text("complete_login_in_browser"),
        )
    } else if busy {
        (
            crate::l10n::text("connecting"),
            crate::l10n::text("please_wait"),
        )
    } else if adding_account {
        (
            crate::l10n::text("add_account"),
            crate::l10n::text("sign_in_to_your_matrix_account"),
        )
    } else {
        (
            crate::l10n::text("welcome_to_mages"),
            crate::l10n::text("sign_in_to_your_matrix_account"),
        )
    };

    let logo = Surface(
        SurfaceConfig {
            color: th.primary_container,
            shape_radius: th.shapes.extra_large,
            modifier: Modifier::new().size(Dp(100.0), Dp(100.0)),
            ..Default::default()
        },
        || {
            Box(Modifier::new()
                .fill_max_size()
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(
                Icon(Symbols::chat)
                    .size(Sp(48.0))
                    .color(th.on_primary_container),
            )
        },
    );

    let title_block = Column(Modifier::new().align_items(AlignItems::CENTER)).child((
        Text(title)
            .size(th.typography.headline_medium)
            .font_weight(FontWeight::BOLD)
            .color(th.on_surface),
        spacer(8.0),
        Text(subtitle)
            .size(th.typography.body_large)
            .color(th.on_surface_variant)
            .text_align(TextAlign::Center),
    ));

    let homeserver_field = OutlinedTextField(
        Modifier::new().fill_max_width(),
        homeserver.clone(),
        {
            let store = store.clone();
            move |v| {
                store.homeserver.set(v);
                store.status.set(None);
                store.homeserver_details.set(None);
                store.begin_probe();
            }
        },
        OutlinedTextFieldConfig {
            label: Some(crate::l10n::text("homeserver")),
            placeholder: Some(crate::l10n::text("homeserver_placeholder")),
            leading_icon: Some(Icon(Symbols::home).size(Sp(24.0))),
            trailing_icon: Some(homeserver_trailing_icon(
                checking,
                server_known,
                password_available || oauth_available || sso_available,
                th.primary,
                th.error,
            )),
            single_line: true,
            enabled: !busy,
            colors: Some(field_colors.clone()),
            ..Default::default()
        },
    );

    let oauth_button = if oauth_in_progress {
        Some(OutlinedButton(
            Modifier::new().fill_max_width(),
            {
                let store = store.clone();
                move || cancel_oauth(&store)
            },
            ButtonConfig {
                content_color: Some(th.error),
                ..Default::default()
            },
            || {
                Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                    Icon(Symbols::close).size(Sp(20.0)),
                    Text(crate::l10n::text("cancel_oauth")),
                ))
            },
        ))
    } else if primary == "oauth" {
        Some(Button(
            Modifier::new().fill_max_width().height(Dp(52.0)),
            {
                let store = store.clone();
                move || login_oauth(&store)
            },
            ButtonConfig {
                enabled: !busy,
                ..Default::default()
            },
            || {
                Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                    Icon(Symbols::security).size(Sp(20.0)),
                    Text(crate::l10n::text("continue_with_oauth")).font_weight(FontWeight::MEDIUM),
                ))
            },
        ))
    } else {
        Some(OutlinedButton(
            Modifier::new().fill_max_width(),
            {
                let store = store.clone();
                move || login_oauth(&store)
            },
            ButtonConfig {
                enabled: !busy,
                ..Default::default()
            },
            || {
                Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                    Icon(Symbols::security).size(Sp(20.0)),
                    Text(crate::l10n::text("continue_with_oauth")),
                ))
            },
        ))
    };

    let qr_button = if qr_available && !oauth_in_progress {
        Some(OutlinedButton(
            Modifier::new().fill_max_width(),
            {
                let store = store.clone();
                move || start_qr_login(&store)
            },
            ButtonConfig {
                enabled: !busy && qr_phase == QrPhase::Idle,
                ..Default::default()
            },
            || {
                Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                    Icon(Symbols::qr_code_2).size(Sp(20.0)),
                    Text(crate::l10n::text("qr_sign_in")),
                ))
            },
        ))
    } else {
        None
    };

    let sso_button = if sso_in_progress {
        Some(OutlinedButton(
            Modifier::new().fill_max_width(),
            {
                let store = store.clone();
                move || cancel_sso(&store)
            },
            ButtonConfig {
                content_color: Some(th.error),
                ..Default::default()
            },
            || {
                Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                    Icon(Symbols::close).size(Sp(20.0)),
                    Text(crate::l10n::text("cancel_sso")),
                ))
            },
        ))
    } else if primary == "sso" {
        Some(Button(
            Modifier::new().fill_max_width().height(Dp(52.0)),
            {
                let store = store.clone();
                move || login_sso(&store)
            },
            ButtonConfig {
                enabled: !busy,
                ..Default::default()
            },
            || {
                Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                    Icon(Symbols::open_in_browser).size(Sp(20.0)),
                    Text(crate::l10n::text("continue_with_sso")).font_weight(FontWeight::MEDIUM),
                ))
            },
        ))
    } else {
        Some(OutlinedButton(
            Modifier::new().fill_max_width(),
            {
                let store = store.clone();
                move || login_sso(&store)
            },
            ButtonConfig {
                enabled: !busy && !oauth_in_progress,
                ..Default::default()
            },
            || {
                Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                    Icon(Symbols::open_in_browser).size(Sp(20.0)),
                    Text(crate::l10n::text("continue_with_sso")),
                ))
            },
        ))
    };

    let (identifier_label, identifier_placeholder, identifier_icon) = match kind {
        PasswordLoginKind::Username => (
            crate::l10n::text("username"),
            crate::l10n::text("username_placeholder"),
            Symbols::person,
        ),
        PasswordLoginKind::Email => (
            crate::l10n::text("email"),
            "alice@example.org".to_string(),
            Symbols::mail,
        ),
        PasswordLoginKind::Phone => (
            crate::l10n::text("phone_number"),
            "5151634567".to_string(),
            Symbols::call,
        ),
    };

    let password_visible = remember_mutable(|| false);
    let eye_icon = if *password_visible.get() {
        Symbols::visibility_off
    } else {
        Symbols::visibility
    };

    let show_password_toggle = primary != "password" && server_known;
    let password_inputs_visible = show_password || primary == "password";

    let password_section = {
        let mut children: Vec<View> = Vec::new();

        if show_password_toggle {
            children.push(TextButton(
                Modifier::new().fill_max_width(),
                {
                    let store = store.clone();
                    move || {
                        if store.busy.get() {
                            return;
                        }
                        store
                            .show_password_login
                            .set(!store.show_password_login.get());
                    }
                },
                ButtonConfig {
                    enabled: !busy,
                    ..Default::default()
                },
                || {
                    Row(Modifier::new()
                        .fill_max_width()
                        .gap(Dp(12.0))
                        .align_items(AlignItems::CENTER))
                    .child((
                        HorizontalDivider(DividerConfig {
                            modifier: Modifier::new().flex_grow(1.0),
                            ..Default::default()
                        }),
                        Text(crate::l10n::text("or_use_password"))
                            .size(th.typography.body_small)
                            .color(th.on_surface_variant),
                        HorizontalDivider(DividerConfig {
                            modifier: Modifier::new().flex_grow(1.0),
                            ..Default::default()
                        }),
                    ))
                },
            ));
        }

        if password_inputs_visible {
            let segments = vec![
                SegmentConfig {
                    label: crate::l10n::text("username"),
                    on_click: {
                        let store = store.clone();
                        Rc::new(move || store.password_login_kind.set(PasswordLoginKind::Username))
                    },
                    enabled: !busy,
                    ..Default::default()
                },
                SegmentConfig {
                    label: crate::l10n::text("email"),
                    on_click: {
                        let store = store.clone();
                        Rc::new(move || store.password_login_kind.set(PasswordLoginKind::Email))
                    },
                    enabled: !busy,
                    ..Default::default()
                },
                SegmentConfig {
                    label: crate::l10n::text("phone"),
                    on_click: {
                        let store = store.clone();
                        Rc::new(move || store.password_login_kind.set(PasswordLoginKind::Phone))
                    },
                    enabled: !busy,
                    ..Default::default()
                },
            ];
            let selected = match kind {
                PasswordLoginKind::Username => 0,
                PasswordLoginKind::Email => 1,
                PasswordLoginKind::Phone => 2,
            };
            children.push(SegmentedButton(
                &[selected],
                segments,
                SegmentedButtonConfig {
                    modifier: Modifier::new().fill_max_width(),
                    ..Default::default()
                },
            ));

            if kind == PasswordLoginKind::Phone {
                children.push(OutlinedTextField(
                    Modifier::new().fill_max_width(),
                    phone_country.clone(),
                    {
                        let store = store.clone();
                        move |v| {
                            let v: String = v.chars().take(2).collect::<String>().to_uppercase();
                            store.phone_country.set(v);
                        }
                    },
                    OutlinedTextFieldConfig {
                        label: Some(crate::l10n::text("country_code")),
                        placeholder: Some("US".to_string()),
                        leading_icon: Some(Icon(Symbols::flag).size(Sp(24.0))),
                        single_line: true,
                        enabled: !busy,
                        colors: Some(field_colors.clone()),
                        ..Default::default()
                    },
                ));
            }

            if kind != PasswordLoginKind::Username {
                children.push(
                    Text(crate::l10n::text(
                        "not_normally_configured_available_for_special_cases",
                    ))
                    .size(th.typography.body_small)
                    .color(th.on_surface_variant),
                );
            }

            children.push(OutlinedTextField(
                Modifier::new().fill_max_width(),
                username.clone(),
                {
                    let store = store.clone();
                    move |v| store.username.set(v)
                },
                OutlinedTextFieldConfig {
                    label: Some(identifier_label),
                    placeholder: Some(identifier_placeholder),
                    leading_icon: Some(Icon(identifier_icon).size(Sp(24.0))),
                    single_line: true,
                    enabled: !busy,
                    colors: Some(field_colors.clone()),
                    ..Default::default()
                },
            ));

            let visibility_toggle = {
                let pv = password_visible.clone();
                IconButton(
                    Icon(eye_icon).size(Sp(24.0)),
                    move || pv.set(!*pv.get()),
                    IconButtonConfig::default(),
                )
            };

            children.push(OutlinedSecureTextField(
                Modifier::new().fill_max_width(),
                password.clone(),
                {
                    let store = store.clone();
                    move |v| store.password.set(v)
                },
                OutlinedTextFieldConfig {
                    label: Some(crate::l10n::text("password")),
                    placeholder: Some(crate::l10n::text("enter_your_password")),
                    leading_icon: Some(Icon(Symbols::lock).size(Sp(24.0))),
                    trailing_icon: Some(visibility_toggle),
                    single_line: true,
                    enabled: !busy,
                    colors: Some(field_colors.clone()),
                    on_submit: Some({
                        let store = store.clone();
                        Rc::new(move |_| try_password_login(&store))
                    }),
                    ..Default::default()
                },
            ));

            children.push(Button(
                Modifier::new().fill_max_width().height(Dp(52.0)),
                {
                    let store = store.clone();
                    move || try_password_login(&store)
                },
                ButtonConfig {
                    enabled: can_submit_password,
                    shape_radius: th.shapes.large,
                    ..Default::default()
                },
                || {
                    if busy && !sso_in_progress && !oauth_in_progress {
                        CircularProgressIndicator(
                            None,
                            CircularProgressIndicatorConfig {
                                modifier: Modifier::new().size(Dp(24.0), Dp(24.0)),
                                ..Default::default()
                            },
                        )
                    } else {
                        Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                            Icon(Symbols::login).size(Sp(20.0)),
                            Text(crate::l10n::text("sign_in"))
                                .size(Sp(16.0))
                                .font_weight(FontWeight::MEDIUM),
                        ))
                    }
                },
            ));
        }

        Column(Modifier::new().fill_max_width().gap(Dp(12.0))).with_children(children)
    };

    let password_section_visible = password_available || !server_known;

    let error_surface = error.filter(|e| !e.trim().is_empty()).map(|message| {
        Surface(
            SurfaceConfig {
                color: th.error_container,
                shape_radius: th.shapes.small,
                modifier: Modifier::new().fill_max_width(),
                ..Default::default()
            },
            || {
                Row(Modifier::new()
                    .padding(Dp(12.0))
                    .gap(Dp(8.0))
                    .align_items(AlignItems::START))
                .child((
                    Icon(Symbols::error)
                        .size(Sp(20.0))
                        .color(th.on_error_container),
                    Text(message)
                        .size(th.typography.body_small)
                        .color(th.on_error_container)
                        .selectable(|_| {}),
                ))
            },
        )
    });

    let card_content = {
        let mut children: Vec<View> = vec![homeserver_field];

        if let Some(button) = oauth_button {
            if oauth_available || oauth_in_progress {
                children.push(button);
            }
        }
        if let Some(button) = qr_button {
            children.push(button);
        }
        if let Some(button) = sso_button {
            if sso_available || sso_in_progress {
                children.push(button);
            }
        }
        if password_section_visible {
            children.push(password_section);
        }
        if let Some(surface) = error_surface {
            children.push(surface);
        }

        Column(
            Modifier::new()
                .fill_max_width()
                .padding(Dp(20.0))
                .gap(Dp(12.0)),
        )
        .with_children(children)
    };

    let card = Card(
        CardConfig {
            modifier: Modifier::new().fill_max_width(),
            container_color: th.surface,
            tonal_elevation: Dp(2.0),
            ..Default::default()
        },
        || card_content,
    );

    let scroll_state = remember_scroll_state("login_scroll");
    let layout = ScrollArea(
        Modifier::new().fill_max_size(),
        scroll_state,
        Column(
            Modifier::new()
                .fill_max_size()
                .padding(Dp(24.0))
                .gap(Dp(0.0))
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER),
        )
        .child((
            logo,
            spacer(32.0),
            title_block,
            spacer(40.0),
            card,
            spacer(24.0),
        )),
    );

    let qr_dialog_state = remember(DialogState::new);
    let qr_active = store.qr_phase.get() != QrPhase::Idle;
    if qr_active != qr_dialog_state.is_visible() {
        if qr_active {
            qr_dialog_state.show();
        } else {
            qr_dialog_state.dismiss();
        }
    }

    ZStack(
        Modifier::new()
            .fill_max_size()
            .background_brush(LinearGradient::vertical(
                th.surface_container_lowest,
                th.surface_container,
            )),
    )
    .child(layout)
    .child(qr_login_dialog(store.clone(), qr_dialog_state))
}

fn homeserver_trailing_icon(
    checking: bool,
    server_known: bool,
    has_method: bool,
    primary: Color,
    error: Color,
) -> View {
    if checking {
        CircularProgressIndicator(
            None,
            CircularProgressIndicatorConfig {
                modifier: Modifier::new().size(Dp(20.0), Dp(20.0)),
                ..Default::default()
            },
        )
    } else if server_known && has_method {
        Icon(Symbols::check_circle).size(Sp(24.0)).color(primary)
    } else if server_known {
        Icon(Symbols::warning).size(Sp(24.0)).color(error)
    } else {
        Box(Modifier::new())
    }
}
