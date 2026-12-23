use std::{cell::Cell, rc::Rc, sync::LazyLock};

use repose_core::TextAlign;
use repose_core::prelude::*;
use repose_material::material3::{
    ButtonConfig, ScrollableTabRowConfig, SecondaryScrollableTabRow, Tab, TextButton, TextField,
    TextFieldConfig,
};
use repose_ui::scroll::{ScrollArea, remember_scroll_state};
use repose_ui::*;

use crate::l10n;
use crate::store::Store;
use crate::theme;

pub struct Emoji {
    pub glyph: &'static str,
    pub name: &'static str,
    category: &'static str,
}

static ENTRIES: LazyLock<Vec<Emoji>> = LazyLock::new(|| {
    include_str!("../../assets/emoji.tsv")
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            Some(Emoji {
                category: parts.next()?,
                glyph: parts.next()?,
                name: parts.next()?,
            })
        })
        .collect()
});

pub fn search(query: &str, limit: usize) -> Vec<&'static Emoji> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    let mut matches = ENTRIES
        .iter()
        .filter_map(|entry| {
            let rank = if entry.glyph == query || entry.name == query {
                0
            } else if entry.name.starts_with(&query) {
                1
            } else if entry
                .name
                .split_whitespace()
                .any(|word| word.starts_with(&query))
            {
                2
            } else if entry.name.contains(&query) {
                3
            } else {
                return None;
            };
            Some((rank, entry))
        })
        .collect::<Vec<_>>();
    matches.sort_by_key(|(rank, _)| *rank);
    matches
        .into_iter()
        .take(limit)
        .map(|(_, entry)| entry)
        .collect()
}

pub fn emoji_browser(store: Rc<Store>, key: &str, choose: Rc<dyn Fn(String)>) -> View {
    emoji_browser_with_text_reaction(store, key, choose, None, None)
}

pub fn emoji_browser_with_text_reaction(
    store: Rc<Store>,
    key: &str,
    choose: Rc<dyn Fn(String)>,
    text_reaction: Option<Rc<dyn Fn(String)>>,
    schedule: Option<Rc<dyn Fn(String)>>,
) -> View {
    let group = remember_with_key(format!("{key}:category"), || signal("smileys".to_string()));
    let touched = remember_with_key(format!("{key}:category-touched"), || Cell::new(false));
    let query = remember_with_key(format!("{key}:query"), || signal(String::new()));
    let recents = remember_with_key(
        format!("{key}:recents"),
        crate::request::Request::<Vec<sages_core::RecentEmojiEntry>>::new,
    );
    let recents_started = remember_with_key(format!("{key}:recents-started"), || Cell::new(false));
    if !recents_started.replace(true) {
        recents.start(
            &store,
            move |client| async move { client.recent_emoji().await },
        );
    }
    let recent_glyphs: Vec<String> = recents
        .value()
        .and_then(Result::ok)
        .map(|entries| {
            entries
                .iter()
                .filter(|entry| !entry.emoji.starts_with("mxc://"))
                .map(|entry| entry.emoji.clone())
                .collect()
        })
        .unwrap_or_default();
    let th = theme();
    let value = query.get();
    let field = TextField(
        Modifier::new().fill_max_width(),
        value.clone(),
        {
            let query = query.clone();
            move |value| query.set(value)
        },
        TextFieldConfig {
            placeholder: Some(l10n::text("search_emoji")),
            single_line: true,
            ..Default::default()
        },
    );
    let mut rows = vec![field];
    let searching = !value.trim().is_empty();
    if let Some(text_reaction) = text_reaction.clone() {
        let trimmed = value.trim().to_owned();
        if !trimmed.is_empty() {
            let label = l10n::text_with("react_with_text", &[&trimmed]);
            let choose_text = text_reaction.clone();
            rows.push(Box(Modifier::new().fill_max_width()).child(TextButton(
                Modifier::new().fill_max_width(),
                move || choose_text(trimmed.clone()),
                ButtonConfig::default(),
                move || Text(label.clone()).max_lines(1).overflow_ellipsize(),
            )));
        }
    }
    if !searching {
        let mut categories: Vec<_> = Vec::new();
        for entry in ENTRIES.iter() {
            if !categories.contains(&entry.category) {
                categories.push(entry.category);
            }
        }
        if !recent_glyphs.is_empty() {
            categories.insert(0, "recent");
        }
        let selected_label = if !touched.get() && !recent_glyphs.is_empty() {
            "recent".to_string()
        } else {
            group.get().to_string()
        };
        let selected_index = categories
            .iter()
            .position(|&category| category == selected_label)
            .unwrap_or(0);
        let tabs = categories
            .into_iter()
            .map(|category| {
                let group = group.clone();
                let touched = touched.clone();
                Tab {
                    label: l10n::text(category),
                    label_view: None,
                    icon: None,
                    enabled: true,
                    interaction_source: None,
                    on_click: Rc::new(move || {
                        touched.set(true);
                        group.set(category.to_owned());
                    }),
                }
            })
            .collect();
        rows.push(SecondaryScrollableTabRow(
            selected_index,
            tabs,
            ScrollableTabRowConfig {
                edge_padding: theme::spacing::MD,
                divider: Some(Box(Modifier::new().gone())),
                ..Default::default()
            },
        ));
    }
    let glyphs: Vec<String> = if searching {
        search(&value, 48)
            .into_iter()
            .map(|entry| entry.glyph.to_string())
            .collect()
    } else if !recent_glyphs.is_empty() && (!touched.get() || group.get() == "recent") {
        recent_glyphs.clone()
    } else {
        ENTRIES
            .iter()
            .filter(|entry| entry.category == group.get())
            .map(|entry| entry.glyph.to_string())
            .collect()
    };
    if glyphs.is_empty() {
        rows.push(
            Text(l10n::text("search_no_results_found"))
                .type_style(th.typography.body_medium)
                .color(th.on_surface_variant)
                .modifier(Modifier::new().padding_values(repose_core::PaddingValues {
                    top: theme::spacing::MD,
                    ..Default::default()
                })),
        );
    } else {
        let tiles = glyphs
            .into_iter()
            .map(|glyph| {
                let choose = choose.clone();
                let glyph_click = glyph.clone();
                let tile = Modifier::new()
                    .size(Dp(48.0), Dp(48.0))
                    .align_items(AlignItems::CENTER)
                    .justify_content(JustifyContent::CENTER);
                let click = move || choose(glyph_click.clone());
                let tile = if let Some(schedule) = schedule.clone() {
                    let key = glyph.clone();
                    super::scheduled::send_later_click(tile, click, move || schedule(key.clone()))
                } else {
                    tile.clickable().on_click(click)
                };
                Box(tile).child(Text(glyph).size(Sp(24.0)).text_align(TextAlign::Center))
            })
            .collect();
        let grid =
            FlowRow(Modifier::new().fill_max_width(), Default::default()).with_children(tiles);
        rows.push(ScrollArea(
            Modifier::new().fill_max_width().max_height(Dp(360.0)),
            remember_scroll_state(format!("{key}:results:{}:{}", group.get(), value.trim())),
            Box(Modifier::new().padding_values(repose_core::PaddingValues {
                left: theme::spacing::MD,
                right: theme::spacing::MD,
                top: theme::spacing::SM,
                bottom: theme::spacing::XL,
            }))
            .child(grid),
        ));
    }
    Column(Modifier::new().fill_max_width().gap(Dp(6.0))).with_children(rows)
}
