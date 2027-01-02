use std::{cell::RefCell, rc::Rc};
use web_time::Duration;

use repose_core::animation::{AnimationSpec, Easing, SpringSpec};
use repose_core::modifier::PaddingValues;
use repose_core::prelude::*;
use repose_core::{
    FontWeight, ImeAction, KeyboardActions, KeyboardOptions, KeyboardType, TextAlign,
    TextObfuscationMode,
};
use repose_material::Icon;
use repose_material::material3::{
    AlertDialog, AlertDialogConfig, Button, ButtonColors, ButtonConfig, Card, CardConfig,
    CircularProgressIndicator, CircularProgressIndicatorConfig, CircularWavyProgressIndicator,
    CircularWavyProgressIndicatorConfig, DialogState, DividerConfig, HorizontalDivider, IconButton,
    IconButtonConfig, OutlinedButton, OutlinedSecureTextField, OutlinedTextField,
    OutlinedTextFieldConfig, SegmentConfig, SegmentedButton, SegmentedButtonConfig, Surface,
    SurfaceConfig, Switch, SwitchConfig, TextButton, TextFieldColors, TextFieldDefaults,
};
use sages_protocol::ProtocolKind;
#[cfg(not(target_family = "wasm"))]
use sages_sdk::{IrcLoginOptions, IrcSasl};
use repose_ui::anim_ext::{
    AnimatedContent, AnimatedContentConfig, AnimatedVisibility, AnimatedVisibilityConfig,
    expandVertically, fadeIn, fadeOut, shrinkVertically,
};
use repose_ui::scroll::{ScrollArea, remember_scroll_state};
use repose_ui::*;

use crate::components::core::{dismiss_dialog, finish_editing, next_field};
use crate::components::qr_login_dialog::qr_login_dialog;
use crate::store::{BrowserLogin, Command, PasswordLoginKind, QrPhase, Store};
use crate::symbols::Symbols;

fn spacer(height_dp: f32) -> View {
    Box(Modifier::new().height(Dp(height_dp)))
}

fn login_spring() -> AnimationSpec {
    AnimationSpec::spring(SpringSpec::new(0.8, 300.0))
}

fn tween_spec(millis: u64) -> AnimationSpec {
    AnimationSpec::tween(Duration::from_millis(millis), Easing::FastOutSlowIn)
}

fn login_title(busy: bool, waiting: Option<&'static str>, adding_account: bool) -> View {
    let (headline, subtitle) = if let Some(key) = waiting {
        (key, "complete_login_in_browser")
    } else if busy {
        ("connecting", "please_wait")
    } else if adding_account {
        ("add_account", "sign_in_to_your_matrix_account")
    } else {
        ("welcome_to_sages", "sign_in_to_your_matrix_account")
    };
    let th = theme();
    AnimatedContent(
        (headline, subtitle),
        move |(headline, subtitle)| {
            Column(
                Modifier::new()
                    .fill_max_width()
                    .align_items(AlignItems::CENTER),
            )
            .child((
                Text(crate::l10n::text(headline))
                    .type_style(th.typography.headline_medium)
                    .font_weight(FontWeight::BOLD)
                    .color(th.on_surface),
                spacer(8.0),
                Text(crate::l10n::text(subtitle))
                    .type_style(th.typography.body_large)
                    .color(th.on_surface_variant)
                    .text_align(TextAlign::Center),
            ))
        },
        AnimatedContentConfig {
            key: "login:title".into(),
            enter: fadeIn(tween_spec(300)),
            exit: fadeOut(tween_spec(300)),
            ..Default::default()
        },
    )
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
    if hs.is_empty()
        || user.is_empty()
        || pass.trim().is_empty()
        || (kind == PasswordLoginKind::Phone && country.encode_utf16().count() != 2)
    {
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
    let protocol = remember_with_key("connect_protocol", || signal(0u8));
    let protocol_index = protocol.get();

    let oauth_available = details.as_ref().is_some_and(|d| d.supports_oauth);
    let sso_available = details.as_ref().is_some_and(|d| d.supports_sso);
    let password_available = details.as_ref().is_some_and(|d| d.supports_password);
    let server_known = details.is_some();
    let on_web = cfg!(target_family = "wasm");
    let qr_available = details.as_ref().is_some_and(|d| d.supports_qr_login) && !on_web;
    let primary = primary_auth(oauth_available, sso_available);

    let can_submit_password = !busy
        && !store.username.get().trim().is_empty()
        && !store.password.get().trim().is_empty()
        && (kind != PasswordLoginKind::Phone || phone_country.trim().encode_utf16().count() == 2);

    let homeserver = store.homeserver.get();
    let username = store.username.get();
    let password = store.password.get();
    let username_focus = remember_with_key("connect_username_focus", FocusRequester::new);
    let password_focus = remember_with_key("connect_password_focus", FocusRequester::new);

    let field_colors = outlined_field_colors(TextFieldDefaults::colors(), th.primary);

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

    let waiting = if oauth_in_progress {
        Some("waiting_for_oauth")
    } else if sso_in_progress {
        Some("waiting_for_sso")
    } else {
        None
    };
    let title_block = match protocol_index {
        1 => protocol_title("Add IRC account", "Connect to your IRC server"),
        2 => protocol_title("Add XMPP account", "Connect to your XMPP account"),
        _ => login_title(busy, waiting, adding_account),
    };

    let homeserver_field = OutlinedTextField(
        Modifier::new().fill_max_width(),
        homeserver.clone(),
        {
            let store = store.clone();
            move |v| {
                store.homeserver.set(v);
                store.begin_probe();
            }
        },
        OutlinedTextFieldConfig {
            label: Some(crate::l10n::text("homeserver")),
            keyboard_options: KeyboardOptions {
                keyboard_type: KeyboardType::Uri,
                ime_action: ImeAction::Done,
                ..KeyboardOptions::DEFAULT
            },
            keyboard_actions: Some(finish_editing()),
            placeholder: Some(crate::l10n::text("homeserver_placeholder")),
            leading_icon: Some(Icon(Symbols::home).size(Sp(24.0))),
            trailing_icon: homeserver_trailing_icon(
                checking,
                server_known,
                password_available || oauth_available || sso_available,
                th.primary,
                th.error,
            ),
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
                move || store.cancel_browser_login()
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
                move || store.start_browser_login(BrowserLogin::OAuth)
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
                move || store.start_browser_login(BrowserLogin::OAuth)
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

    let qr_button = if qr_available {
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
                move || store.cancel_browser_login()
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
                move || store.start_browser_login(BrowserLogin::Sso)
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
                move || store.start_browser_login(BrowserLogin::Sso)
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
        let mut section = Vec::new();

        if show_password_toggle {
            section.push(TextButton(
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
                            modifier: Modifier::new().weight(1.0),
                            ..Default::default()
                        }),
                        Text(crate::l10n::text("or_use_password"))
                            .type_style(th.typography.body_small)
                            .color(th.on_surface_variant)
                            .single_line(),
                        HorizontalDivider(DividerConfig {
                            modifier: Modifier::new().weight(1.0),
                            ..Default::default()
                        }),
                    ))
                },
            ));
        }

        let fields = {
            let mut children = Vec::new();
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
                        keyboard_options: KeyboardOptions {
                            ime_action: ImeAction::Next,
                            ..KeyboardOptions::DEFAULT
                        },
                        keyboard_actions: Some(next_field(username_focus.clone())),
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
                    .type_style(th.typography.body_small)
                    .color(th.on_surface_variant),
                );
            }

            children.push(OutlinedTextField(
                Modifier::new()
                    .fill_max_width()
                    .focus_requester(username_focus.as_ref().clone()),
                username.clone(),
                {
                    let store = store.clone();
                    move |v| store.username.set(v)
                },
                OutlinedTextFieldConfig {
                    label: Some(identifier_label),
                    keyboard_options: KeyboardOptions {
                        keyboard_type: match kind {
                            PasswordLoginKind::Username => KeyboardType::Text,
                            PasswordLoginKind::Email => KeyboardType::Email,
                            PasswordLoginKind::Phone => KeyboardType::Phone,
                        },
                        ime_action: ImeAction::Next,
                        ..KeyboardOptions::DEFAULT
                    },
                    keyboard_actions: Some(next_field(password_focus.clone())),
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
                    move || {
                        let reveal = !*pv.get();
                        pv.set(reveal);
                    },
                    IconButtonConfig::default(),
                )
            };

            children.push(OutlinedSecureTextField(
                Modifier::new()
                    .fill_max_width()
                    .focus_requester(password_focus.as_ref().clone()),
                password.clone(),
                {
                    let store = store.clone();
                    move |v| store.password.set(v)
                },
                OutlinedTextFieldConfig {
                    label: Some(crate::l10n::text("password")),
                    placeholder: Some(crate::l10n::text("enter_your_password")),
                    leading_icon: Some(Icon(Symbols::lock_filled).size(Sp(24.0))),
                    trailing_icon: Some(visibility_toggle),
                    single_line: true,
                    enabled: !busy,
                    colors: Some(field_colors.clone()),
                    text_obfuscation_mode: if *password_visible.get() {
                        TextObfuscationMode::Visible
                    } else {
                        TextObfuscationMode::Hidden
                    },
                    keyboard_options: KeyboardOptions {
                        ime_action: ImeAction::Done,
                        ..KeyboardOptions::SECURE_TEXT_FIELD
                    },
                    keyboard_actions: Some(KeyboardActions {
                        on_done: Some({
                            let store = store.clone();
                            Rc::new(move |_| {
                                repose_core::clear_focus(false);
                                try_password_login(&store);
                            })
                        }),
                        ..Default::default()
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
                        CircularWavyProgressIndicator(
                            None,
                            CircularWavyProgressIndicatorConfig {
                                size: Dp(24.0),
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
            Column(Modifier::new().fill_max_width().gap(Dp(12.0))).with_children(children)
        };

        section.push(AnimatedVisibility(
            password_inputs_visible,
            fields,
            AnimatedVisibilityConfig {
                key: "login:password-fields".into(),
                enter: fadeIn(tween_spec(300)) + expandVertically(login_spring()),
                exit: fadeOut(tween_spec(200)) + shrinkVertically(login_spring()),
                ..Default::default()
            },
        ));
        Column(Modifier::new().fill_max_width().gap(Dp(12.0))).with_children(section)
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
                        .type_style(th.typography.body_small)
                        .color(th.on_error_container)
                        .selectable(|_| {}),
                ))
            },
        )
    });

    let enter_tween = fadeIn(tween_spec(300)) + expandVertically(tween_spec(300));
    let exit_tween = fadeOut(tween_spec(200)) + shrinkVertically(tween_spec(200));
    let mut card_children = vec![homeserver_field];
    card_children.push(AnimatedVisibility(
        oauth_available || oauth_in_progress,
        oauth_button.unwrap_or_else(|| Box(Modifier::new())),
        AnimatedVisibilityConfig {
            key: "login:oauth".into(),
            enter: enter_tween.clone(),
            exit: exit_tween.clone(),
            ..Default::default()
        },
    ));
    if let Some(qr) = qr_button {
        card_children.push(qr);
    }
    card_children.push(AnimatedVisibility(
        !on_web && (sso_available || sso_in_progress),
        sso_button.unwrap_or_else(|| Box(Modifier::new())),
        AnimatedVisibilityConfig {
            key: "login:sso".into(),
            enter: enter_tween.clone(),
            exit: exit_tween.clone(),
            ..Default::default()
        },
    ));
    card_children.push(AnimatedVisibility(
        password_section_visible,
        password_section,
        AnimatedVisibilityConfig {
            key: "login:password".into(),
            enter: enter_tween.clone(),
            exit: exit_tween.clone(),
            ..Default::default()
        },
    ));
    card_children.push(AnimatedVisibility(
        error_surface.is_some(),
        error_surface.unwrap_or_else(|| Box(Modifier::new())),
        AnimatedVisibilityConfig {
            key: "login:error".into(),
            enter: enter_tween,
            exit: exit_tween,
            ..Default::default()
        },
    ));
    let card = if protocol_index == 0 {
        let card_content = Column(
            Modifier::new()
                .fill_max_width()
                .padding(Dp(20.0))
                .animate_content_size(login_spring())
                .gap(Dp(12.0)),
        )
        .with_children(card_children);
        Card(
            CardConfig {
                modifier: Modifier::new().fill_max_width(),
                container_color: th.surface,
                tonal_elevation: Dp(2.0),
                ..Default::default()
            },
            || card_content,
        )
    } else {
        protocol_card(store.clone(), protocol.clone())
    };

    let insets = repose_core::locals::window_insets();
    let top_dp = Px(insets.top).to_dp();
    let bottom_dp = Px(insets.bottom).to_dp();
    let ime_extra_dp = Px((insets.ime_bottom - insets.bottom).max(0.0)).to_dp();
    let viewport_h = (repose_core::locals::get_window_container_height()
        - top_dp.0
        - bottom_dp.0
        - ime_extra_dp.0)
        .max(0.0);
    let scroll_state = remember_scroll_state("login_scroll");
    let layout = ScrollArea(
        Modifier::new()
            .fill_max_size()
            .padding_values(PaddingValues {
                bottom: ime_extra_dp,
                ..Default::default()
            }),
        scroll_state,
        Column(
            Modifier::new()
                .fill_max_width()
                .flex_shrink(0.0)
                .min_height(Dp(viewport_h))
                .padding(Dp(24.0))
                .gap(Dp(0.0))
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER),
        )
        .child((
            logo,
            spacer(32.0),
            title_block,
            spacer(24.0),
            protocol_picker(store.clone(), protocol.clone()),
            spacer(16.0),
            card,
            spacer(24.0),
        )),
    );

    let modifier = Modifier::new()
        .fill_max_size()
        .padding_values(PaddingValues {
            top: top_dp,
            bottom: bottom_dp,
            left: Px(insets.left).to_dp(),
            right: Px(insets.right).to_dp(),
        });
    let modifier = modifier.background_brush(crate::theme::login_background());
    let mut screen = ZStack(modifier).child(layout);
    let dialog = remember_with_key("login-qr-dialog", DialogState::new);
    if qr_phase != QrPhase::Idle {
        dialog.show();
        screen = screen.child(qr_login_dialog(store.clone(), dialog));
    } else {
        dismiss_dialog(dialog);
    }
    let gate = store.local_network_gate.get();
    let gate_asked = store.local_network_asked.get();
    let granted = gate.is_some() && gate_asked && crate::platform::has_local_network_permission();
    if granted {
        store.local_network_gate.set(None);
        store.begin_probe();
    }
    let dialog = remember_with_key("login-local-network-dialog", DialogState::new);
    if gate.is_some() && !granted {
        dialog.show();
        let confirm_store = store.clone();
        let dismiss_store = store.clone();
        let dismiss = Rc::new(move || dismiss_store.local_network_gate.set(None));
        let cancel = dismiss.clone();
        screen = screen.child(AlertDialog(
            dialog,
            Text(crate::l10n::text("local_network_permission_title")),
            Text(crate::l10n::text("local_network_permission_subtitle")),
            TextButton(
                Modifier::new(),
                move || {
                    if gate_asked {
                        crate::platform::open_app_permission_settings();
                    } else {
                        let _ = confirm_store
                            .commands
                            .send(crate::store::Command::RequestLocalNetworkPermission);
                    }
                },
                ButtonConfig::default(),
                || {
                    Text(crate::l10n::text(if gate_asked {
                        "local_network_open_settings"
                    } else {
                        "local_network_allow_access"
                    }))
                },
            ),
            Some(TextButton(
                Modifier::new(),
                move || cancel(),
                ButtonConfig::default(),
                || Text(crate::l10n::text("local_network_not_now")),
            )),
            AlertDialogConfig {
                properties: repose_material::material3::DialogProperties {
                    on_dismiss_request: Some(dismiss),
                    ..Default::default()
                },
                ..Default::default()
            },
        ));
    } else {
        dismiss_dialog(dialog);
    }
    screen
}

fn homeserver_trailing_icon(
    checking: bool,
    server_known: bool,
    has_method: bool,
    primary: Color,
    error: Color,
) -> Option<View> {
    if checking {
        Some(CircularProgressIndicator(
            None,
            CircularProgressIndicatorConfig {
                modifier: Modifier::new().size(Dp(20.0), Dp(20.0)),
                ..Default::default()
            },
        ))
    } else if server_known && has_method {
        Some(Icon(Symbols::check_circle).size(Sp(24.0)).color(primary))
    } else if server_known {
        Some(Icon(Symbols::warning).size(Sp(24.0)).color(error))
    } else {
        None
    }
}

fn protocol_title(headline: &str, subtitle: &str) -> View {
    let th = theme();
    Column(
        Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER),
    )
    .child((
        Text(headline.to_owned())
            .type_style(th.typography.headline_medium)
            .font_weight(FontWeight::BOLD)
            .color(th.on_surface),
        spacer(8.0),
        Text(subtitle.to_owned())
            .type_style(th.typography.body_large)
            .color(th.on_surface_variant)
            .text_align(TextAlign::Center),
    ))
}

fn protocol_picker(store: Rc<Store>, protocol: Rc<Signal<u8>>) -> View {
    let mut values: Vec<(u8, &'static str)> = vec![(0, "Matrix")];
    #[cfg(not(target_family = "wasm"))]
    values.push((1, "IRC"));
    values.push((2, "XMPP"));
    let selected = values
        .iter()
        .position(|(value, _)| *value == protocol.get())
        .unwrap_or(0);
    let segments = values
        .into_iter()
        .map(|(value, label)| {
            let picker = protocol.clone();
            let picker_store = store.clone();
            SegmentConfig {
                label: label.to_owned(),
                on_click: Rc::new(move || {
                    picker.set(value);
                    picker_store.sdk_login_error.set(None);
                    picker_store.status.set(None);
                }),
                enabled: true,
                ..Default::default()
            }
        })
        .collect();
    SegmentedButton(
        &[selected],
        segments,
        SegmentedButtonConfig {
            modifier: Modifier::new().fill_max_width(),
            ..Default::default()
        },
    )
}

fn protocol_card(store: Rc<Store>, protocol: Rc<Signal<u8>>) -> View {
    let content = match protocol.get() {
        2 => xmpp_protocol_form(store.clone()),
        #[cfg(not(target_family = "wasm"))]
        1 => irc_protocol_form(store.clone()),
        _ => Text("Unsupported protocol".to_owned()),
    };
    Card(
        CardConfig {
            modifier: Modifier::new().fill_max_width(),
            container_color: theme().surface,
            tonal_elevation: Dp(2.0),
            ..Default::default()
        },
        || content,
    )
}

#[cfg(not(target_family = "wasm"))]
fn irc_protocol_form(store: Rc<Store>) -> View {
    let edit_target = remember_with_key("irc_edit_target", || signal(None::<String>));
    let nick = remember_with_key("irc_add_nick", || signal(String::new()));
    let server = remember_with_key("irc_add_server", || signal("irc.libera.chat".to_owned()));
    let port = remember_with_key("irc_add_port", || signal("6697".to_owned()));
    let tls = remember_with_key("irc_add_tls", || signal(true));
    let sasl = remember_with_key("irc_add_sasl", || signal(0u8));
    let password = remember_with_key("irc_add_password", || signal(String::new()));
    let server_password =
        remember_with_key("irc_add_server_password", || signal(String::new()));
    let bouncer = remember_with_key("irc_add_bouncer", || signal(String::new()));
    let channels = remember_with_key("irc_add_channels", || signal(String::new()));

    let pending = store.sdk_login_pending.get();
    let error = store.sdk_login_error.get();
    let editing = edit_target.get().is_some();
    let port_valid = port.get().trim().parse::<u16>().is_ok();
    let ready = !nick.get().trim().is_empty()
        && !server.get().trim().is_empty()
        && port_valid;
    let sasl_text = match sasl.get() {
        0 => "SASL: PLAIN",
        1 => "SASL: SCRAM-SHA-256",
        2 => "SASL: EXTERNAL",
        _ => "SASL: NONE",
    };
    let button_text = if pending {
        "Connecting…"
    } else if editing {
        "Save IRC account"
    } else {
        "Connect IRC"
    };

    let mut form: Vec<View> = Vec::new();
    if editing {
        form.push(Text("Edit IRC account".to_owned()));
    }
    form.push(OutlinedTextField(
        Modifier::new().fill_max_width(),
        nick.get(),
        {
            let field = nick.clone();
            move |value| field.set(value)
        },
        OutlinedTextFieldConfig {
            label: Some("Nick".to_owned()),
            single_line: true,
            ..Default::default()
        },
    ));
    form.push(OutlinedTextField(
        Modifier::new().fill_max_width(),
        server.get(),
        {
            let field = server.clone();
            move |value| field.set(value)
        },
        OutlinedTextFieldConfig {
            label: Some("Server".to_owned()),
            single_line: true,
            ..Default::default()
        },
    ));
    form.push(OutlinedTextField(
        Modifier::new().fill_max_width(),
        port.get(),
        {
            let field = port.clone();
            move |value| field.set(value)
        },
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
            .gap(Dp(8.0)))
        .child((
            Text("TLS".to_owned()),
            Switch(
                tls.get(),
                {
                    let field = tls.clone();
                    move |checked| field.set(checked)
                },
                SwitchConfig::default(),
            ),
        )),
    );
    form.push(Button(
        Modifier::new(),
        {
            let field = sasl.clone();
            move || field.set((field.get() + 1) % 4)
        },
        ButtonConfig::default(),
        move || Text(sasl_text),
    ));
    form.push(OutlinedTextField(
        Modifier::new().fill_max_width(),
        password.get(),
        {
            let field = password.clone();
            move |value| field.set(value)
        },
        OutlinedTextFieldConfig {
            label: Some("SASL password".to_owned()),
            single_line: true,
            ..Default::default()
        },
    ));
    form.push(OutlinedTextField(
        Modifier::new().fill_max_width(),
        channels.get(),
        {
            let field = channels.clone();
            move |value| field.set(value)
        },
        OutlinedTextFieldConfig {
            label: Some("Channels (comma separated)".to_owned()),
            single_line: true,
            ..Default::default()
        },
    ));
    form.push(OutlinedTextField(
        Modifier::new().fill_max_width(),
        server_password.get(),
        {
            let field = server_password.clone();
            move |value| field.set(value)
        },
        OutlinedTextFieldConfig {
            label: Some("Server password (optional)".to_owned()),
            single_line: true,
            ..Default::default()
        },
    ));
    form.push(OutlinedTextField(
        Modifier::new().fill_max_width(),
        bouncer.get(),
        {
            let field = bouncer.clone();
            move |value| field.set(value)
        },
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
        Modifier::new().fill_max_width().height(Dp(52.0)),
        {
            let submit_store = store.clone();
            let submit_edit = edit_target.clone();
            let submit_nick = nick.clone();
            let submit_server = server.clone();
            let submit_port = port.clone();
            let submit_tls = tls.clone();
            let submit_sasl = sasl.clone();
            let submit_password = password.clone();
            let submit_server_password = server_password.clone();
            let submit_bouncer = bouncer.clone();
            let submit_channels = channels.clone();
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
                    account_id: submit_edit.get(),
                    options,
                });
            }
        },
        ButtonConfig {
            enabled: ready && !pending,
            ..Default::default()
        },
        move || {
            Text(button_text.to_owned())
                .size(Sp(16.0))
                .font_weight(FontWeight::MEDIUM)
        },
    ));
    Column(
        Modifier::new()
            .fill_max_width()
            .gap(Dp(12.0)),
    )
    .with_children(form)
}

fn xmpp_protocol_form(store: Rc<Store>) -> View {
    let jid = remember_with_key("xmpp_add_jid", || signal(String::new()));
    let password = remember_with_key("xmpp_add_password", || signal(String::new()));
    let error = store.sdk_login_error.get();
    let jid_ready = jid.get().contains('@');
    Column(
        Modifier::new()
            .fill_max_width()
            .gap(Dp(12.0)),
    )
    .with_children(vec![
        OutlinedTextField(
            Modifier::new().fill_max_width(),
            jid.get(),
            {
                let field = jid.clone();
                move |value| field.set(value)
            },
            OutlinedTextFieldConfig {
                label: Some("JID (user@domain)".to_owned()),
                single_line: true,
                ..Default::default()
            },
        ),
        OutlinedTextField(
            Modifier::new().fill_max_width(),
            password.get(),
            {
                let field = password.clone();
                move |value| field.set(value)
            },
            OutlinedTextFieldConfig {
                label: Some("Password".to_owned()),
                single_line: true,
                ..Default::default()
            },
        ),
        if let Some(message) = error {
            Text(message).color(theme().error)
        } else {
            Box(Modifier::new())
        },
        Button(
            Modifier::new().fill_max_width().height(Dp(52.0)),
            {
                let submit_store = store.clone();
                let submit_jid = jid.clone();
                let submit_password = password.clone();
                move || {
                    let user = submit_jid.get().trim().to_owned();
                    if !user.contains('@') {
                        return;
                    }
                    submit_store.sdk_login_error.set(None);
                    let _ = submit_store.commands.send(Command::SdkLogin {
                        protocol: ProtocolKind::Xmpp,
                        user,
                        secret: submit_password.get(),
                    });
                }
            },
            ButtonConfig {
                enabled: jid_ready,
                ..Default::default()
            },
            || {
                Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                    Icon(Symbols::login).size(Sp(20.0)),
                    Text("Connect XMPP".to_owned())
                        .size(Sp(16.0))
                        .font_weight(FontWeight::MEDIUM),
                ))
            },
        ),
    ])
}
