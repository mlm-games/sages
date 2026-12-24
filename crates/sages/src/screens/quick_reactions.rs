use std::{collections::HashMap, rc::Rc};

use repose_core::PaddingValues;
use repose_core::prelude::*;
use repose_core::{FontWeight, Sp};
use repose_material::Icon;
use repose_material::material3::{
    ButtonConfig, ButtonDefaults, DropdownMenu, DropdownMenuConfig, DropdownMenuEntry,
    DropdownMenuItem, FilledTonalButton, IconButton, IconButtonConfig, MenuState, ModalBottomSheet,
    Scaffold, ScaffoldConfig, SheetState, Surface, SurfaceConfig, TextButton, TopAppBar,
    TopAppBarConfig,
};
use repose_ui::lazy_states::{LazyColumnConfig, LazyColumnState};
use repose_ui::scroll::HorizontalScrollArea;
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

fn add_reaction(store: &Store, key: String) {
    let mut list = parse_quick_reactions(&store.settings.get().quick_reactions);
    if !list.contains(&key) {
        list.push(key);
        store.update_settings(|settings| settings.quick_reactions = encode_quick_reactions(&list));
    }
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
    // The original keeps GIF/WebP animations (and TGS frames) alive.
    let cache_key = Store::file_image_key(key, 64);
    if let Some(handle) = store.animated_image_handle(&cache_key) {
        return Image(Modifier::new().size(Dp(size), Dp(size)), handle)
            .image_fit(repose_core::ImageFit::Contain);
    }
    store.request_image_file(key, 64);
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
                .type_style(th.typography.body_large)
                .single_line()
                .overflow_ellipsize(),
        );
        if let Some(name) = pack_name {
            column = column.child(
                Text(name)
                    .type_style(th.typography.body_small)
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
        Text(key.clone()).size(Sp(24.0)).single_line().modifier(
            Modifier::new().weight(1.0).padding_values(PaddingValues {
                left: Dp(4.0),
                ..PaddingValues::default()
            }),
        )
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
        )
        .semantics(Semantics::new(Role::Button).with_label(l10n::text("more_options"))),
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
                .min_height(Dp(60.0))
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
    let request = remember_with_key(
        format!(
            "quick:packs:{:?}:{}",
            store.active_account.get(),
            store.pack_revision.get()
        ),
        || {
            let request = crate::request::Request::new();
            request.start(&store, |core| async move {
                core.list_all_image_packs(false).await
            });
            request
        },
    );
    let packs = request.value().and_then(Result::ok).unwrap_or_default();
    let th = theme();
    let reactions = parse_quick_reactions(&store.settings.get().quick_reactions);
    let back = store.clone();
    let reset_store = store.clone();
    let count = reactions.len();
    let emoji_sheet = remember_with_key("quick:emoji-sheet", SheetState::modal);
    let pack_sheet = remember_with_key("quick:pack-sheet", SheetState::modal);

    let bar = TopAppBar(
        Text(l10n::text("setting_quick_reactions"))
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
            .type_style(th.typography.body_medium)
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
        HorizontalScrollArea(
            Modifier::new().fill_max_width(),
            remember_with_key(
                "quick:chips-scroll",
                repose_core::scroll::HorizontalScrollState::new,
            ),
            Row(Modifier::new().gap(theme::spacing::SM)).with_children(chips),
        )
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
                    .type_style(th.typography.label_large)
                    .font_weight(FontWeight::MEDIUM)
                    .color(th.on_surface_variant),
                current_body,
            ))
        },
    );

    let description = Text(l10n::text("setting_quick_reactions_description"))
        .type_style(th.typography.body_medium)
        .color(th.on_surface_variant)
        .modifier(Modifier::new().padding_values(PaddingValues {
            bottom: theme::spacing::XS,
            ..PaddingValues::default()
        }));

    let mut image_info: HashMap<String, (String, String)> = HashMap::new();
    for pack in packs.iter() {
        let pack_name = pack
            .display_name
            .as_ref()
            .or(pack.source_room_name.as_ref())
            .unwrap_or(&pack.source_room);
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

    let open_emoji = emoji_sheet.clone();
    let open_pack = pack_sheet.clone();
    let packs_loading = request.pending();
    let pack_button = |icon, label: String, enabled: bool, click: Rc<dyn Fn()>| {
        FilledTonalButton(
            Modifier::new().weight(1.0),
            move || click(),
            ButtonConfig {
                enabled,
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
            true,
            Rc::new(move || open_emoji.show()),
        ),
        pack_button(
            Symbols::image,
            l10n::text("quick_reactions_from_packs"),
            !packs_loading,
            Rc::new(move || open_pack.show()),
        ),
    ));

    let body = Column(
        Modifier::new()
            .fill_max_width()
            .padding_values(PaddingValues {
                left: theme::spacing::LG,
                right: theme::spacing::LG,
                top: theme::spacing::SM,
                bottom: Dp(32.0),
            })
            .gap(theme::spacing::SM),
    )
    .child((description, current_card, from_packs, rows));

    let emoji_sheet_view =
        emoji_picker_sheet(store.clone(), emoji_sheet.clone(), pack_sheet.clone());
    let pack_sheet_view = pack_picker_sheet(store.clone(), pack_sheet.clone(), packs);

    super::layout::stacked(
        super::layout::page(bar, super::layout::scrolling("quick:reactions", body), None),
        ZStack(Modifier::new().fill_max_size()).child((emoji_sheet_view, pack_sheet_view)),
    )
}

fn emoji_picker_sheet(store: Rc<Store>, state: Rc<SheetState>, pack_state: Rc<SheetState>) -> View {
    if !state.is_visible() {
        return ModalBottomSheet(
            state,
            Modifier::new(),
            Box(Modifier::new()),
            Default::default(),
        );
    }
    let choose_store = store.clone();
    let dismiss_sheet = state.clone();
    let open_packs = state.clone();
    let content = Column(Modifier::new().fill_max_width()).child((
        Row(Modifier::new()
            .fill_max_width()
            .padding_values(PaddingValues {
                left: Dp(12.0),
                right: Dp(12.0),
                ..PaddingValues::default()
            })
            .justify_content(JustifyContent::FLEX_END))
        .child(TextButton(
            Modifier::new(),
            move || {
                open_packs.dismiss();
                pack_state.show();
            },
            ButtonConfig::default(),
            || {
                Row(Modifier::new().gap(Dp(4.0)).align_items(AlignItems::CENTER)).child((
                    Icon(Symbols::image).size(Sp(18.0)),
                    Text(l10n::text("quick_reactions_from_packs")),
                ))
            },
        )),
        crate::components::emoji_picker::emoji_browser(
            choose_store.clone(),
            "quick:emoji",
            Rc::new(move |emoji| {
                add_reaction(&choose_store, emoji);
                dismiss_sheet.dismiss();
            }),
            Rc::new({
                let state = state.clone();
                move || state.dismiss()
            }),
        ),
    ));
    ModalBottomSheet(state, Modifier::new(), content, Default::default())
}

fn pack_picker_sheet(
    store: Rc<Store>,
    state: Rc<SheetState>,
    packs: Rc<Vec<sages_core::ImagePackSummary>>,
) -> View {
    if !state.is_visible() {
        return ModalBottomSheet(
            state,
            Modifier::new(),
            Box(Modifier::new()),
            Default::default(),
        );
    }
    let choose = store.clone();
    let dismiss = state.clone();
    let content = crate::components::reactions::image_picker(
        store,
        "quick:pack",
        packs,
        false,
        Rc::new(move |url| {
            add_reaction(&choose, url);
            dismiss.dismiss();
        }),
    );
    ModalBottomSheet(state, Modifier::new(), content, Default::default())
}
