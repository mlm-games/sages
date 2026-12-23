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

fn action_row(store: Rc<Store>, action: &'static str, index: usize) -> View {
    let th = theme();
    let drag_store = store.clone();
    let drop_store = store.clone();
    let handle = IconButton(
        Icon(Symbols::drag_handle)
            .size(Sp(24.0))
            .color(th.on_surface_variant),
        || {},
        IconButtonConfig {
            modifier: Modifier::new().on_drag_start(move |_| Some(drag_payload(index))),
            ..Default::default()
        },
    );
    let row = Row(Modifier::new()
        .fill_max_width()
        .height(Dp(56.0))
        .padding_values(repose_core::PaddingValues {
            left: theme::spacing::LG,
            right: theme::spacing::LG,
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
            .type_style(th.typography.body_large)
            .modifier(Modifier::new().weight(1.0)),
        handle,
    ));

    Surface(
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width().on_drop(move |event| {
                let Some(from) = downcast_drag_payload::<usize>(&event.payload) else {
                    return false;
                };
                if *from == index {
                    return false;
                }
                let order = parse_message_menu_order(&drop_store.settings.get().message_menu_order);
                let next = move_item(&order, *from, index);
                let encoded = encode_message_menu_order(&next);
                drop_store.update_settings(|settings| {
                    settings.message_menu_order = encoded.clone();
                });
                true
            }),
            ..Default::default()
        },
        move || row.clone(),
    )
}

pub fn message_menu_screen(store: Rc<Store>) -> View {
    let th = theme();
    let order = parse_message_menu_order(&store.settings.get().message_menu_order);
    let back = store.clone();
    let reset_store = store.clone();

    let bar = TopAppBar(
        Text(l10n::text("setting_message_menu_order"))
            .type_style(th.typography.title_large)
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
            .type_style(th.typography.body_medium)
            .color(th.on_surface_variant)
            .modifier(Modifier::new().padding_values(repose_core::PaddingValues {
                left: theme::spacing::LG,
                right: theme::spacing::LG,
                top: theme::spacing::SM,
                bottom: theme::spacing::SM,
            })),
    ];
    for (index, action) in order.iter().enumerate() {
        children.push(action_row(store.clone(), action, index));
    }

    super::layout::page(
        bar,
        super::layout::scrolling("menu:order", super::layout::rows(children)),
        None,
    )
}
