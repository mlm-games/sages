use std::rc::Rc;

use repose_core::PaddingValues;
use repose_core::prelude::*;
use repose_core::{FontWeight, Sp};
use repose_material::Icon;
use repose_material::material3::{
    ButtonConfig, IconButton, IconButtonConfig, Scaffold, ScaffoldConfig, Surface, SurfaceConfig,
    TextButton, TopAppBar, TopAppBarConfig,
};
use repose_ui::*;

use crate::components::message_menu::{
    action_icon, action_label_key, encode_message_menu_order, parse_message_menu_order,
};
use crate::l10n;
use crate::store::Store;
use crate::symbols::Symbols;
use crate::theme;

fn move_item(order: &[&'static str], from: usize, to: usize) -> Vec<&'static str> {
    let mut out = order.to_vec();
    if from >= out.len() || to >= out.len() {
        return out;
    }
    let item = out.remove(from);
    out.insert(to, item);
    out
}

fn action_row(
    store: Rc<Store>,
    action: &'static str,
    index: usize,
    can_up: bool,
    can_down: bool,
) -> View {
    let th = theme();
    let mut actions: Vec<View> = Vec::new();

    if can_up {
        let up_store = store.clone();
        let up_order = parse_message_menu_order(&store.settings.get().message_menu_order);
        actions.push(IconButton(
            Icon(Symbols::arrow_upward).size(Sp(20.0)),
            move || {
                let next = move_item(&up_order, index, index - 1);
                let encoded = encode_message_menu_order(&next);
                up_store.update_settings(|settings| {
                    settings.message_menu_order = encoded.clone();
                });
            },
            IconButtonConfig::default(),
        ));
    }

    if can_down {
        let down_store = store.clone();
        let down_order = parse_message_menu_order(&store.settings.get().message_menu_order);
        actions.push(IconButton(
            Icon(Symbols::arrow_downward).size(Sp(20.0)),
            move || {
                let next = move_item(&down_order, index, index + 1);
                let encoded = encode_message_menu_order(&next);
                down_store.update_settings(|settings| {
                    settings.message_menu_order = encoded.clone();
                });
            },
            IconButtonConfig::default(),
        ));
    }

    let row = Row(Modifier::new()
        .fill_max_width()
        .height(Dp(56.0))
        .padding_values(repose_core::PaddingValues {
            left: theme::spacing::LG,
            right: theme::spacing::SM,
            top: Dp::ZERO,
            bottom: Dp::ZERO,
        })
        .gap(theme::spacing::MD)
        .align_items(AlignItems::CENTER))
    .child((
        Icon(action_icon(action))
            .size(Sp(22.0))
            .color(th.on_surface_variant),
        Text(l10n::text(&action_label_key(action)))
            .size(th.typography.body_large)
            .modifier(Modifier::new().weight(1.0)),
        Row(Modifier::new().gap(Dp(2.0))).with_children(actions),
    ));

    Surface(
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width(),
            ..Default::default()
        },
        move || row,
    )
}

pub fn message_menu_screen(store: Rc<Store>) -> View {
    let th = theme();
    let order = parse_message_menu_order(&store.settings.get().message_menu_order);
    let back = store.clone();
    let reset_store = store.clone();
    let count = order.len();

    let bar = TopAppBar(
        Text(l10n::text("setting_message_menu_order"))
            .size(th.typography.title_large)
            .font_weight(FontWeight::SEMI_BOLD),
        None,
        Some(IconButton(
            Icon(Symbols::arrow_back).size(Sp(24.0)),
            move || back.pop_route(),
            IconButtonConfig::default(),
        )),
        vec![TextButton(
            Modifier::new(),
            move || {
                reset_store.update_settings(|settings| {
                    settings.message_menu_order = String::new();
                });
            },
            ButtonConfig::default(),
            || Text(l10n::text("reset")),
        )],
        TopAppBarConfig {
            modifier: Modifier::new().fill_max_width(),
            ..Default::default()
        },
    );

    let mut children: Vec<View> = vec![
        Text(l10n::text("message_menu_order_hint"))
            .size(th.typography.body_medium)
            .color(th.on_surface_variant)
            .modifier(Modifier::new().padding_values(repose_core::PaddingValues {
                left: theme::spacing::LG,
                right: theme::spacing::LG,
                top: theme::spacing::SM,
                bottom: theme::spacing::SM,
            })),
    ];
    for (index, action) in order.iter().enumerate() {
        children.push(action_row(
            store.clone(),
            action,
            index,
            index > 0,
            index + 1 < count,
        ));
    }

    super::layout::page(
        bar,
        super::layout::scrolling("menu:order", super::layout::rows(children)),
        None,
    )
}
