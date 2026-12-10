use std::{cell::RefCell, rc::Rc, time::Duration};

use repose_core::animation::{AnimationSpec, Easing, SpringSpec};
use repose_core::modifier::PaddingValues;
use repose_core::prelude::*;
use repose_core::{FontWeight, TextAlign};
use repose_material::Icon;
use repose_material::material3::{
    Button, ButtonColors, ButtonConfig, Card, CardConfig, CircularProgressIndicator,
    CircularProgressIndicatorConfig, CircularWavyProgressIndicator,
    CircularWavyProgressIndicatorConfig, DialogState, DividerConfig, HorizontalDivider, IconButton,
    IconButtonConfig, OutlinedButton, OutlinedSecureTextField, OutlinedTextField,
    OutlinedTextFieldConfig, SegmentConfig, SegmentedButton, SegmentedButtonConfig, Surface,
    SurfaceConfig, TextButton, TextFieldColors, TextFieldDefaults,
};
use repose_ui::anim::{animate_f32, animate_f32_from};
use repose_ui::scroll::{ScrollArea, remember_scroll_state};
use repose_ui::*;

use crate::components::qr_login_dialog::qr_login_dialog;
use crate::store::{BrowserLogin, Command, PasswordLoginKind, QrPhase, Store};
use crate::symbols::Symbols;

fn spacer(height_dp: f32) -> View {
    Box(Modifier::new().height(Dp(height_dp)))
}

fn login_tween(millis: u64) -> AnimationSpec {
    AnimationSpec::tween(Duration::from_millis(millis), Easing::FastOutSlowIn)
}

fn login_spring() -> AnimationSpec {
    AnimationSpec::spring(SpringSpec::new(0.8, 300.0))
}

fn login_section(key: u64, content: Option<View>, spring: bool, spacing: bool) -> Option<View> {
    let snapshot = remember_with_key(format!("login-section:{key}"), || {
        RefCell::new(None::<View>)
    });
    let height = remember_mutable_with_key(format!("login-height:{key}"), || 0.0f32);
    let visible = content.is_some();
    let target = if visible { 1.0 } else { 0.0 };
    let tween = login_tween(if visible { 300 } else { 200 });
    let opacity = animate_f32(format!("login-opacity:{key}"), target, tween);
    let size = if spring {
        animate_f32(format!("login-size:{key}"), target, login_spring())
    } else {
        opacity
    };
    let content = if let Some(content) = content {
        snapshot.replace(Some(content.clone()));
        content
    } else if size <= 0.0 && opacity <= 0.0 {
        snapshot.replace(None);
        return None;
    } else {
        snapshot.borrow().clone()?
    };

    let full_height = *height.get();
    let mut outer = Modifier::new()
        .key(key)
        .fill_max_width()
        .flex_shrink(0.0)
        .clip_to_bounds()
        .alpha(opacity.clamp(0.0, 1.0));
    if !visible {
        outer = outer.hit_passthrough();
    }
    let mut inner = Modifier::new()
        .fill_max_width()
        .flex_shrink(0.0)
        .on_size_changed(move |size| height.set_neq(size.y));
    if spacing {
        inner = inner.padding_values(PaddingValues {
            left: Dp::ZERO,
            right: Dp::ZERO,
            top: Dp(12.0),
            bottom: Dp::ZERO,
        });
    }
    if !visible || (size - 1.0).abs() > 0.001 {
        outer = outer.height(Dp((full_height * size).max(0.0)));
        inner = inner
            .absolute()
            .inset(Some(Dp::ZERO), None, Some(Dp::ZERO), Some(Dp::ZERO));
    }

    Some(Column(outer).child(Column(inner).child(content)))
}

fn login_title(busy: bool, waiting: Option<&'static str>, adding_account: bool) -> View {
    let state = if let Some(key) = waiting {
        (key, "complete_login_in_browser")
    } else if busy {
        ("connecting", "please_wait")
    } else if adding_account {
        ("add_account", "sign_in_to_your_matrix_account")
    } else {
        ("welcome_to_sages", "sign_in_to_your_matrix_account")
    };
    let previous = remember_state_with_key("login-title-state", || (state, state, 0u64));
    let (mut old, current, mut version) = *previous.borrow();
    if current != state {
        old = current;
        version += 1;
        previous.replace((old, state, version));
    }
    let progress = if version == 0 {
        1.0
    } else {
        animate_f32_from(
            format!("login-title-fade:{version}"),
            0.0,
            1.0,
            login_tween(300),
        )
    };
    let th = theme();
    let title = |(headline, subtitle), opacity| {
        Column(
            Modifier::new()
                .align_items(AlignItems::CENTER)
                .alpha(opacity),
        )
        .child((
            Text(crate::l10n::text(headline))
                .size(th.typography.headline_medium)
                .font_weight(FontWeight::BOLD)
                .color(th.on_surface),
            spacer(8.0),
            Text(crate::l10n::text(subtitle))
                .size(th.typography.body_large)
                .color(th.on_surface_variant)
                .text_align(TextAlign::Center),
        ))
    };
    let mut frame = Column(
        Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER),
    )
    .child(title(state, progress));
    if progress < 1.0 {
        frame = frame.child(
            Box(Modifier::new()
                .absolute()
                .inset(Some(Dp::ZERO), Some(Dp::ZERO), Some(Dp::ZERO), None)
                .align_items(AlignItems::CENTER)
                .hit_passthrough()
                .hidden_from_accessibility())
            .child(title(old, 1.0 - progress)),
        );
    }
    frame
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
    let fields_ready = if kind == PasswordLoginKind::Phone {
        country.len() == 2
    } else {
        !user.is_empty()
    };
    if hs.is_empty() || !fields_ready || pass.is_empty() {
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
    let title_block = login_title(busy, waiting, adding_account);

    let homeserver_field = OutlinedTextField(
        Modifier::new().fill_max_width().key(1),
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
            placeholder: Some(crate::l10n::text("homeserver_placeholder")),
            leading_icon: Some(Icon(Symbols::home).size(Sp(24.0))),
            trailing_icon: Some(Box(Modifier::new().size(Dp(24.0), Dp(24.0)))),
            single_line: true,
            enabled: !busy,
            colors: Some(field_colors.clone()),
            ..Default::default()
        },
    );
    let homeserver_field = Column(Modifier::new().fill_max_width().key(1)).child((
        homeserver_field,
        Box(Modifier::new()
            .absolute()
            .inset(None, Some(Dp::ZERO), Some(Dp(12.0)), Some(Dp::ZERO))
            .width(Dp(24.0))
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::CENTER)
            .hit_passthrough()
            .key(2))
        .child(homeserver_trailing_icon(
            checking,
            server_known,
            password_available || oauth_available || sso_available,
            th.primary,
            th.error,
        )),
    ));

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

    let show_password_toggle = primary != "password" && server_known && !show_password;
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
                            .size(th.typography.body_small)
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

        let fields = password_inputs_visible.then(|| {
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
        });

        section.extend(login_section(6, fields, true, show_password_toggle));
        Column(Modifier::new().fill_max_width()).with_children(section)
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

    let qr_button = qr_button.map(|button| {
        Column(Modifier::new().key(2).fill_max_width()).child((spacer(12.0), button))
    });
    let actions = [
        login_section(
            1,
            oauth_button.filter(|_| oauth_available || oauth_in_progress),
            false,
            true,
        ),
        qr_button,
        login_section(
            3,
            sso_button.filter(|_| sso_available || sso_in_progress),
            false,
            true,
        ),
        login_section(
            4,
            password_section_visible.then_some(password_section),
            false,
            true,
        ),
        login_section(5, error_surface, false, true),
    ];
    let card_content = Column(
        Modifier::new()
            .fill_max_width()
            .padding(Dp(20.0))
            .animate_content_size(login_spring()),
    )
    .child(homeserver_field)
    .child(
        Column(Modifier::new().fill_max_width())
            .with_children(actions.into_iter().flatten().collect()),
    );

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

    let insets = repose_core::locals::window_insets();
    let modifier = Modifier::new()
        .fill_max_size()
        .padding_values(PaddingValues {
            top: Px(insets.top).to_dp(),
            bottom: Px(insets.bottom.max(insets.ime_bottom)).to_dp(),
            left: Px(insets.left).to_dp(),
            right: Px(insets.right).to_dp(),
        });
    #[cfg(not(target_os = "android"))]
    let modifier = modifier.background_brush(crate::theme::login_background());
    let mut screen = ZStack(modifier).child(layout);
    if qr_phase != QrPhase::Idle {
        let dialog = remember_with_key("login-qr-dialog", DialogState::new);
        dialog.show();
        screen = screen.child(qr_login_dialog(store, dialog));
    }
    screen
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
