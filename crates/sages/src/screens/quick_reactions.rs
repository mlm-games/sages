use std::{collections::HashMap, rc::Rc};

use repose_core::PaddingValues;
use repose_core::prelude::*;
use repose_core::{FontWeight, Sp};
use repose_material::Icon;
use repose_material::material3::{
    ButtonConfig, ButtonDefaults, DialogState, DropdownMenu, DropdownMenuConfig, DropdownMenuEntry,
    DropdownMenuItem, FilledTonalButton, IconButton, IconButtonConfig, MenuState, Scaffold,
    ScaffoldConfig, Surface, SurfaceConfig, TextButton, TopAppBar, TopAppBarConfig,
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
    key.starts_with("mxc://")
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

fn reaction_preview(store: &Store, key: &str, size: f32) -> View {
    let cache_key = format!("{key}@64");
    if let Some(handle) = store.image_handle(&cache_key) {
        return Image(Modifier::new().size(Dp(size), Dp(size)), handle)
            .image_fit(repose_core::ImageFit::Contain);
    }
    store.request_image(key, 64);
    Box(Modifier::new()
        .size(Dp(size), Dp(size))
        .clip_rounded(Dp(4.0))
        .background(theme().surface_variant))
}

fn reaction_row(
    store: Rc<Store>,
    key: String,
    shortcode: Option<String>,
    pack_name: Option<String>,
    index: usize,
    can_up: bool,
    can_down: bool,
) -> View {
    let th = theme();
    let image = is_image_reaction(&key);
    let current: Vec<String> = parse_quick_reactions(&store.settings.get().quick_reactions);
    let menu_state = remember_with_key(format!("quick:menu:{key}"), MenuState::new);

    let mut entries = Vec::new();
    {
        let st = store.clone();
        let list = current.clone();
        let mut item = DropdownMenuItem::new(l10n::text("move_up"), move || {
            let next = move_reaction(&list, index, index - 1);
            st.update_settings(|settings| {
                settings.quick_reactions = encode_quick_reactions(&next);
            });
        })
        .leading_icon(Icon(Symbols::arrow_upward).size(Sp(24.0)));
        if !can_up {
            item = item.disabled();
        }
        entries.push(DropdownMenuEntry::Item(item));
    }
    {
        let st = store.clone();
        let list = current.clone();
        let mut item = DropdownMenuItem::new(l10n::text("move_down"), move || {
            let next = move_reaction(&list, index, index + 1);
            st.update_settings(|settings| {
                settings.quick_reactions = encode_quick_reactions(&next);
            });
        })
        .leading_icon(Icon(Symbols::arrow_downward).size(Sp(24.0)));
        if !can_down {
            item = item.disabled();
        }
        entries.push(DropdownMenuEntry::Item(item));
    }
    entries.push(DropdownMenuEntry::Divider);
    {
        let st = store.clone();
        let list = current;
        let remove_key = key.clone();
        entries.push(DropdownMenuEntry::Item(
            DropdownMenuItem::new(l10n::text("remove"), move || {
                let next = remove_reaction(&list, &remove_key);
                st.update_settings(|settings| {
                    settings.quick_reactions = encode_quick_reactions(&next);
                });
            })
            .leading_icon(Icon(Symbols::delete).size(Sp(24.0)).color(th.error)),
        ));
    }

    let label: View = if image {
        let title = shortcode
            .map(|code| format!(":{code}:"))
            .unwrap_or_else(|| l10n::text("image"));
        let mut column = Column(Modifier::new().weight(1.0)).child(
            Text(title)
                .size(th.typography.body_large)
                .single_line()
                .overflow_ellipsize(),
        );
        if let Some(name) = pack_name {
            column = column.child(
                Text(name)
                    .size(th.typography.body_small)
                    .color(th.on_surface_variant)
                    .single_line()
                    .overflow_ellipsize(),
            );
        }
        Row(Modifier::new()
            .fill_max_width()
            .gap(theme::spacing::MD)
            .align_items(AlignItems::CENTER))
        .child((reaction_preview(&store, &key, 32.0), column))
    } else {
        Text(key.clone())
            .size(Sp(24.0))
            .single_line()
            .modifier(Modifier::new().weight(1.0))
    };

    let more = DropdownMenu(
        menu_state.clone(),
        Modifier::new(),
        IconButton(
            Icon(Symbols::more_vert)
                .size(Sp(24.0))
                .color(th.on_surface_variant),
            {
                let menu = menu_state.clone();
                move || menu.open()
            },
            IconButtonConfig::default(),
        ),
        entries,
        DropdownMenuConfig::default(),
    );

    Surface(
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width(),
            shape_radius: Dp(14.0),
            color: th.surface_container_low,
            ..Default::default()
        },
        move || {
            Row(Modifier::new()
                .fill_max_width()
                .height(Dp(60.0))
                .padding_values(PaddingValues {
                    left: theme::spacing::MD,
                    right: theme::spacing::XS,
                    top: theme::spacing::XS,
                    bottom: theme::spacing::XS,
                })
                .align_items(AlignItems::CENTER))
            .child((label.clone(), more))
        },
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
                    reaction_preview(&store, key, 26.0)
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

    let mut image_info: HashMap<String, (String, String)> = HashMap::new();
    for pack in store.image_packs.get() {
        let pack_name = pack
            .display_name
            .or(pack.source_room_name)
            .unwrap_or(pack.source_room);
        for image in &pack.images {
            image_info.insert(
                image.mxc_url.clone(),
                (image.shortcode.clone(), pack_name.clone()),
            );
        }
    }
    let ranked = reactions.clone();
    let rows = Column(Modifier::new().fill_max_width().gap(theme::spacing::SM));
    let mut rows = rows;
    for (index, key) in ranked.iter().enumerate() {
        let info = image_info.get(key);
        rows = rows.child(reaction_row(
            store.clone(),
            key.clone(),
            info.map(|(code, _)| code.clone()),
            info.map(|(_, name)| name.clone()),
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
    .child((header, from_packs, rows));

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
