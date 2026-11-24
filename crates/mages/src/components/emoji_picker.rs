use std::{rc::Rc, sync::LazyLock};

use repose_core::prelude::*;
use repose_material::material3::{OutlinedTextField, OutlinedTextFieldConfig, TextButton};
use repose_ui::scroll::{HorizontalScrollArea, ScrollArea, remember_scroll_state};
use repose_ui::*;

use crate::l10n;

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

pub fn emoji_browser(key: &str, choose: Rc<dyn Fn(String)>) -> View {
    let group = remember_with_key(format!("{key}:category"), || signal("smileys"));
    let query = remember_with_key(format!("{key}:query"), || signal(String::new()));
    let th = theme();
    let value = query.get();
    let field = OutlinedTextField(
        Modifier::new().fill_max_width(),
        value.clone(),
        {
            let query = query.clone();
            move |value| query.set(value)
        },
        OutlinedTextFieldConfig {
            placeholder: Some(l10n::text("search_emoji")),
            shape_radius: Some(Dp(16.0)),
            ..Default::default()
        },
    );
    let mut rows = vec![field];
    if value.trim().is_empty() {
        let mut categories = ENTRIES
            .iter()
            .map(|entry| entry.category)
            .collect::<Vec<_>>();
        categories.dedup();
        let choices = categories
            .into_iter()
            .map(|category| {
                let picker = group.clone();
                let color = if category == group.get() {
                    th.primary
                } else {
                    th.on_surface_variant
                };
                TextButton(
                    Modifier::new(),
                    move || picker.set(category),
                    Default::default(),
                    move || Text(l10n::text(category)).color(color),
                )
            })
            .collect();
        rows.push(HorizontalScrollArea(
            Modifier::new().fill_max_width(),
            remember_with_key(
                format!("{key}:category-scroll"),
                repose_core::scroll::HorizontalScrollState::new,
            ),
            Row(Modifier::new().gap(Dp(4.0))).with_children(choices),
        ));
    }
    let entries = if value.trim().is_empty() {
        ENTRIES
            .iter()
            .filter(|entry| entry.category == group.get())
            .collect::<Vec<_>>()
    } else {
        search(&value, 48)
    };
    if entries.is_empty() {
        rows.push(Text(l10n::text("search_no_results_found")).color(th.on_surface_variant));
    } else {
        let tiles = entries
            .into_iter()
            .map(|entry| {
                let choose = choose.clone();
                Box(Modifier::new()
                    .size(Dp(44.0), Dp(44.0))
                    .align_items(AlignItems::CENTER)
                    .justify_content(JustifyContent::CENTER)
                    .on_click(move || choose(entry.glyph.to_string())))
                .child(Text(entry.glyph).size(Sp(22.0)))
            })
            .collect();
        let grid = FlowRow(
            Modifier::new().fill_max_width().gap(Dp(4.0)),
            Default::default(),
        )
        .with_children(tiles);
        rows.push(ScrollArea(
            Modifier::new().fill_max_width().max_height(Dp(288.0)),
            remember_scroll_state(format!("{key}:results:{}", group.get())),
            grid,
        ));
    }
    Column(Modifier::new().fill_max_width().gap(Dp(6.0))).with_children(rows)
}
