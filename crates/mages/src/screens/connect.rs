use std::rc::Rc;

use repose_core::prelude::*;
use repose_material::material3::{Button, ButtonConfig, OutlinedButton, SecureTextField, TextField, TextFieldConfig};
use repose_ui::*;

use crate::store::{Command, Store};

fn try_login(store: &Rc<Store>) {
    if store.busy.get() {
        return;
    }
    let hs = store.homeserver.get();
    let user = store.username.get();
    let pass = store.password.get();
    if hs.trim().is_empty() || user.trim().is_empty() || pass.is_empty() {
        return;
    }
    store.busy.set(true);
    store.status.set(None);
    let _ = store.commands.send(Command::Login {
        homeserver: hs.trim().to_string(),
        username: user.trim().to_string(),
        password: pass,
    });
}

pub fn connect_screen(store: Rc<Store>) -> View {
    let busy = store.busy.get();
    let error = store.status.get();
    let can_submit = !busy
        && !store.homeserver.get().trim().is_empty()
        && !store.username.get().trim().is_empty()
        && !store.password.get().is_empty();

    let homeserver = store.homeserver.get();
    let username = store.username.get();
    let password = store.password.get();

    let hs_set = store.clone();
    let user_set = store.clone();
    let pass_set = store.clone();
    let button_store = store.clone();
    let button_store2 = store.clone();
    let submit_store = store.clone();
    let on_submit = Some(Rc::new(move |_: String| try_login(&submit_store)) as Rc<dyn Fn(String)>);

    Column(
        Modifier::new()
            .fill_max_size()
            .padding(Dp(24.0))
            .justify_content(JustifyContent::CENTER)
            .align_items(AlignItems::CENTER),
    )
    .child((
        Text("Mages"),
        Text("Sign in to your Matrix account"),
        Column(Modifier::new().width(Dp(420.0)).gap(Dp(12.0))).child((
            TextField(
                Modifier::new().fill_max_width(),
                homeserver,
                move |v| hs_set.homeserver.set(v),
                TextFieldConfig {
                    label: Some("Homeserver".into()),
                    placeholder: Some("https://matrix.org".into()),
                    single_line: true,
                    ..Default::default()
                },
            ),
            TextField(
                Modifier::new().fill_max_width(),
                username,
                move |v| user_set.username.set(v),
                TextFieldConfig {
                    label: Some(crate::l10n::text("username")),
                    single_line: true,
                    ..Default::default()
                },
            ),
            SecureTextField(
                Modifier::new().fill_max_width(),
                password,
                move |v| pass_set.password.set(v),
                TextFieldConfig {
                    label: Some(crate::l10n::text("password")),
                    single_line: true,
                    on_submit,
                    ..Default::default()
                },
            ),
            Button(
                Modifier::new().fill_max_width().height(Dp(48.0)),
                move || try_login(&button_store),
                ButtonConfig {
                    enabled: can_submit,
                    ..Default::default()
                },
                || Text(crate::l10n::text("sign_in")),
            ),
            OutlinedButton(
                Modifier::new().fill_max_width().height(Dp(48.0)),
                {
                    let store = button_store2.clone();
                    move || {
                        if store.busy.get() {
                            return;
                        }
                        let hs = store.homeserver.get();
                        if hs.trim().is_empty() {
                            return;
                        }
                        store.busy.set(true);
                        store.status.set(None);
                        let _ = store.commands.send(Command::LoginSso {
                            homeserver: hs.trim().to_string(),
                        });
                    }
                },
                ButtonConfig {
                    enabled: !busy && !store.homeserver.get().trim().is_empty(),
                    ..Default::default()
                },
                || Text("Sign in with browser"),
            ),
            Text(error.unwrap_or_default()),
        )),
    ))
}
