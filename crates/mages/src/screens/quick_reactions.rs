use std::rc::Rc;

use repose_core::PaddingValues;
use repose_core::prelude::*;
use repose_core::{FontWeight, Sp};
use repose_material::Icon;
use repose_material::material3::{
    ButtonConfig, ButtonDefaults, DialogState, FilledTonalButton, IconButton, IconButtonConfig,
    Scaffold, ScaffoldConfig, Surface, SurfaceConfig, TextButton, TopAppBar, TopAppBarConfig,
};
use repose_ui::lazy::LazyColumn;
use repose_ui::lazy_states::{LazyColumnConfig, LazyColumnState};
use repose_ui::*;

use crate::components::message_menu::parse_quick_reactions;
use crate::l10n;
use crate::store::Store;
use crate::symbols::Symbols;
use crate::theme;

const REACTION_ROW_HEIGHT: f32 = 64.0;

fn stable_u64(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut hasher);
    hasher.finish()
}

fn is_image_reaction(key: &str) -> bool {
    key.starts_with("http://") || key.starts_with("https://")
}

fn move_reaction(list: &[String], from: usize, to: usize) -> Vec<String> {
    let mut out = list.to_vec();
    if from >= out.len() || to >= out.len() {
        return out;
    }
    let value = out.remove(from);
    out.insert(to, value);
    out
}

fn remove_reaction(list: &[String], key: &str) -> Vec<String> {
    list.iter().filter(|k| k.as_str() != key).cloned().collect()
}

fn add_reaction(list: &[String], key: &str) -> Vec<String> {
    if list.iter().any(|k| k == key) {
        return list.to_vec();
    }
    let mut out = list.to_vec();
    out.push(key.to_string());
    out
}

fn encode_quick_reactions(list: &[String]) -> String {
    let mut out = String::from("[");
    for (index, item) in list.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push('"');
        for ch in item.chars() {
            if ch == '"' || ch == '\\' {
                out.push('\\');
            }
            out.push(ch);
        }
        out.push('"');
    }
    out.push(']');
    out
}

fn row_height(_key: &String) -> f32 {
    REACTION_ROW_HEIGHT
}

fn reaction_row(store: Rc<Store>, key: String, index: usize, can_up: bool, can_down: bool) -> View {
    let th = theme();
    let image = is_image_reaction(&key);
    let current: Vec<String> = parse_quick_reactions(&store.settings.get().quick_reactions);

    let mut actions: Vec<View> = Vec::new();

    if can_up {
        let up_store = store.clone();
        let up_current = current.clone();
        actions.push(IconButton(
            Icon(Symbols::arrow_upward).size(Sp(20.0)),
            move || {
                let next = move_reaction(&up_current, index, index - 1);
                let encoded = encode_quick_reactions(&next);
                up_store.update_settings(|settings| {
                    settings.quick_reactions = encoded.clone();
                });
            },
            IconButtonConfig::default(),
        ));
    }

    if can_down {
        let down_store = store.clone();
        let down_current = current.clone();
        actions.push(IconButton(
            Icon(Symbols::arrow_downward).size(Sp(20.0)),
            move || {
                let next = move_reaction(&down_current, index, index + 1);
                let encoded = encode_quick_reactions(&next);
                down_store.update_settings(|settings| {
                    settings.quick_reactions = encoded.clone();
                });
            },
            IconButtonConfig::default(),
        ));
    }

    let remove_store = store.clone();
    let remove_key = key.clone();
    let remove_current = current;
    actions.push(IconButton(
        Icon(Symbols::delete).size(Sp(20.0)).color(th.error),
        move || {
            let next = remove_reaction(&remove_current, &remove_key);
            let encoded = encode_quick_reactions(&next);
            remove_store.update_settings(|settings| {
                settings.quick_reactions = encoded.clone();
            });
        },
        IconButtonConfig::default(),
    ));

    let label = if image {
        Text(l10n::text("image"))
            .size(th.typography.body_large)
            .color(th.on_surface)
    } else {
        Text(key.clone()).size(Sp(24.0))
    };

    let row = Row(Modifier::new()
        .fill_max_width()
        .height(Dp(60.0))
        .padding_values(repose_core::PaddingValues {
            left: theme::spacing::MD,
            right: theme::spacing::XS,
            top: theme::spacing::XS,
            bottom: theme::spacing::XS,
        })
        .gap(theme::spacing::SM)
        .align_items(AlignItems::CENTER))
    .child((
        label,
        Space(Modifier::new().weight(1.0)),
        Row(Modifier::new().gap(Dp(2.0))).with_children(actions),
    ));

    Surface(
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width(),
            shape_radius: Dp(14.0),
            color: th.surface_container_low,
            ..Default::default()
        },
        move || row,
    )
}

pub fn quick_reactions_screen(store: Rc<Store>) -> View {
    let th = theme();
    let reactions = parse_quick_reactions(&store.settings.get().quick_reactions);
    let back = store.clone();
    let reset_store = store.clone();
    let count = reactions.len();
    let emoji_state = remember_with_key("quick:emoji-dialog", DialogState::new);
    let pack_state = remember_with_key("quick:pack-dialog", DialogState::new);

    let bar = TopAppBar(
        Text(l10n::text("setting_quick_reactions"))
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
                    settings.quick_reactions = String::new();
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

    let current_body: View = if reactions.is_empty() {
        Text(l10n::text("no_quick_reactions"))
            .size(th.typography.body_medium)
            .color(th.on_surface_variant)
    } else {
        let chips: Vec<View> = reactions
            .iter()
            .map(|key| {
                let glyph = if is_image_reaction(key) {
                    Text(l10n::text("image")).size(Sp(13.0))
                } else {
                    Text(key.clone()).size(Sp(26.0))
                };
                Box(Modifier::new()
                    .size(Dp(44.0), Dp(44.0))
                    .clip_rounded(Dp(22.0))
                    .background(th.surface_container_high)
                    .align_items(AlignItems::CENTER)
                    .justify_content(JustifyContent::CENTER))
                .child(glyph)
            })
            .collect();
        FlowRow(Modifier::new().fill_max_width(), Default::default()).with_children(chips)
    };

    let current_card = Surface(
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width(),
            shape_radius: Dp(16.0),
            color: th.surface_container_low,
            ..Default::default()
        },
        move || {
            Column(
                Modifier::new()
                    .padding(theme::spacing::MD)
                    .gap(theme::spacing::SM),
            )
            .child((
                Text(l10n::text("quick_reactions"))
                    .size(th.typography.label_large)
                    .font_weight(FontWeight::MEDIUM)
                    .color(th.on_surface_variant),
                current_body,
            ))
        },
    );

    let header = Column(Modifier::new().fill_max_width().gap(theme::spacing::SM)).child((
        Text(l10n::text("setting_quick_reactions_description"))
            .size(th.typography.body_medium)
            .color(th.on_surface_variant),
        current_card,
    ));

    let ranked = reactions.clone();
    let rows = Column(Modifier::new().fill_max_width().gap(theme::spacing::SM));
    let mut rows = rows;
    for (index, key) in ranked.iter().enumerate() {
        rows = rows.child(reaction_row(
            store.clone(),
            key.clone(),
            index,
            index > 0,
            index + 1 < count,
        ));
    }

    let open_emoji = emoji_state.clone();
    let open_pack = pack_state.clone();
    let pack_button = |icon, label: String, click: Rc<dyn Fn()>| {
        FilledTonalButton(
            Modifier::new().weight(1.0),
            move || click(),
            ButtonConfig {
                content_padding: Some(ButtonDefaults::ICON_CONTENT_PADDING),
                ..Default::default()
            },
            move || {
                Row(Modifier::new()
                    .gap(ButtonDefaults::ICON_SPACING)
                    .align_items(AlignItems::CENTER))
                .child((Icon(icon).size(Sp(18.0)), Text(label).single_line()))
            },
        )
    };
    let from_packs = Row(Modifier::new().fill_max_width().gap(theme::spacing::SM)).child((
        pack_button(
            Symbols::add_reaction,
            l10n::text("sticker_pack_emoticon"),
            Rc::new(move || open_emoji.show()),
        ),
        pack_button(
            Symbols::image,
            l10n::text("quick_reactions_from_packs"),
            Rc::new(move || open_pack.show()),
        ),
    ));

    let body = Column(
        Modifier::new()
            .fill_max_width()
            .padding(theme::spacing::LG)
            .gap(theme::spacing::SM),
    )
    .child((header, rows, from_packs));

    let emojis = [
        "😀", "😃", "😄", "😁", "😂", "😊", "😍", "🥰", "😎", "🤔", "👍", "👎", "👏", "🙏", "🎉",
        "🔥", "❤️", "✅", "❌", "🚀",
    ];
    let mut emoji_tiles: Vec<View> = Vec::new();
    for emoji in emojis {
        let st = store.clone();
        let value = emoji.to_string();
        let label = value.clone();
        emoji_tiles.push(TextButton(
            Modifier::new(),
            move || {
                let mut list = parse_quick_reactions(&st.settings.get().quick_reactions);
                let key = value.clone();
                if !list.contains(&key) {
                    list.push(key);
                }
                st.update_settings(|s| s.quick_reactions = encode_quick_reactions(&list));
            },
            ButtonConfig::default(),
            move || Text(label.clone()).size(Sp(26.0)),
        ));
    }
    let emoji_close = emoji_state.clone();
    let emoji_dialog = super::layout::form(
        emoji_state,
        l10n::text("sticker_pack_emoticon"),
        FlowRow(Modifier::new().fill_max_width(), Default::default()).with_children(emoji_tiles),
        super::layout::button(l10n::text("close"), true, move || emoji_close.dismiss()),
    );

    let mut pack_rows: Vec<View> = Vec::new();
    for pack in store.image_packs.get() {
        for image in pack.images {
            let st = store.clone();
            let value = image.mxc_url.clone();
            pack_rows.push(super::layout::action_row(
                image
                    .body
                    .clone()
                    .unwrap_or_else(|| image.shortcode.clone()),
                Some(value.clone()),
                crate::symbols::Symbols::image,
                move || {
                    let mut list = parse_quick_reactions(&st.settings.get().quick_reactions);
                    let key = value.clone();
                    if !list.contains(&key) {
                        list.push(key);
                    }
                    st.update_settings(|s| s.quick_reactions = encode_quick_reactions(&list));
                },
            ));
        }
    }
    if pack_rows.is_empty() {
        pack_rows.push(Text(l10n::text("no_quick_reactions")));
    }
    let pack_close = pack_state.clone();
    let pack_dialog = super::layout::form(
        pack_state,
        l10n::text("quick_reactions_from_packs"),
        Column(Modifier::new().fill_max_width()).with_children(pack_rows),
        super::layout::button(l10n::text("close"), true, move || pack_close.dismiss()),
    );

    super::layout::stacked(
        super::layout::page(bar, super::layout::scrolling("quick:reactions", body), None),
        ZStack(Modifier::new().fill_max_size()).child((emoji_dialog, pack_dialog)),
    )
}
