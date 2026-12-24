use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::LazyLock,
};

use repose_core::TextAlign;
use repose_core::prelude::*;
use repose_material::material3::{
    ButtonConfig, ScrollableTabRowConfig, SecondaryScrollableTabRow, Tab, TextButton, TextField,
    TextFieldConfig,
};
use repose_ui::*;

use super::core::pad_hv;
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

static FOLD: LazyLock<HashMap<char, &str>> = LazyLock::new(|| {
    include_str!("../../assets/emoji-fold.tsv")
        .lines()
        .map(|line| {
            let mut chars = line.chars();
            (
                chars.next().unwrap(),
                chars.as_str().trim_start_matches('\t'),
            )
        })
        .collect()
});

fn fold(value: &str) -> String {
    let lower = value.to_lowercase();
    if lower.is_ascii() {
        return lower;
    }
    let mut text = String::with_capacity(lower.len());
    for ch in lower.chars() {
        match FOLD.get(&ch) {
            Some(replacement) => text.push_str(replacement),
            None => text.push(ch),
        }
    }
    text
}

fn bare_glyph(value: &str) -> String {
    let mut glyph = value.replace('\u{fe0f}', "");
    for tone in '🏻'..='🏿' {
        if glyph.ends_with(tone) {
            glyph.pop();
        }
    }
    glyph
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

struct SearchEntry {
    emoji: &'static Emoji,
    bare: String,
    name: String,
    keywords: &'static str,
}

static INDEX: LazyLock<Vec<SearchEntry>> = LazyLock::new(|| {
    let annotations: HashMap<_, _> = include_str!("../../assets/emoji-keywords.tsv")
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .collect();
    let mut seen = HashSet::new();
    ENTRIES
        .iter()
        .filter(|emoji| seen.insert((emoji.glyph, emoji.name)))
        .map(|emoji| SearchEntry {
            emoji,
            bare: bare_glyph(emoji.glyph),
            name: fold(emoji.name),
            keywords: annotations.get(emoji.glyph).copied().unwrap_or_default(),
        })
        .collect()
});

impl SearchEntry {
    fn rank(&self, glyph: &str, query: &str, terms: &[&str]) -> Option<usize> {
        if self.bare == glyph {
            return Some(0);
        }
        if self.name == query {
            return Some(1);
        }
        if self.name.starts_with(query) {
            return Some(2);
        }
        if terms.iter().all(|&term| self.name.contains(term)) {
            return Some(
                if terms
                    .iter()
                    .all(|&term| words(&self.name).any(|word| word == term))
                {
                    3
                } else if terms
                    .iter()
                    .all(|&term| words(&self.name).any(|word| word.starts_with(term)))
                {
                    4
                } else {
                    5
                },
            );
        }
        if !terms.iter().all(|&term| self.keywords.contains(term)) {
            return None;
        }
        let mut rank = 8;
        for annotation in self.keywords.split('|') {
            if annotation == query {
                return Some(6);
            }
            if annotation.starts_with(query) {
                rank = 7;
            }
        }
        Some(rank)
    }
}

pub fn search(query: &str) -> Vec<&'static Emoji> {
    let trimmed = query.trim();
    let query = fold(trimmed);
    if query.trim().is_empty() {
        return Vec::new();
    }
    let glyph = bare_glyph(trimmed);
    let mut terms: Vec<_> = words(&query).collect();
    if terms.is_empty() {
        terms.push(&query);
    }
    let mut matches: [Vec<&Emoji>; 9] = Default::default();
    for entry in INDEX.iter() {
        if let Some(rank) = entry.rank(&glyph, &query, &terms) {
            matches[rank].push(entry.emoji);
        }
    }
    matches.into_iter().flatten().take(48).collect()
}

pub fn emoji_browser(
    store: Rc<Store>,
    key: &str,
    choose: Rc<dyn Fn(String)>,
    dismiss: Rc<dyn Fn()>,
) -> View {
    emoji_browser_with_text_reaction(store, key, choose, None, Rc::new(move |_| dismiss()))
}

pub fn emoji_browser_with_text_reaction(
    store: Rc<Store>,
    key: &str,
    choose: Rc<dyn Fn(String)>,
    text_reaction: Option<Rc<dyn Fn(String)>>,
    on_long_click: Rc<dyn Fn(String)>,
) -> View {
    let query = remember_with_key(format!("{key}:query"), || signal(String::new()));
    let recents = remember_with_key(
        format!("{key}:recents"),
        crate::request::Request::<Vec<sages_core::RecentEmojiEntry>>::new,
    );
    let recents_started = remember_with_key(
        format!(
            "{key}:recents-started:{}",
            store.recent_emoji_revision.get()
        ),
        || Cell::new(false),
    );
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
    let group = remember_with_key(
        format!("{key}:category:{}", !recent_glyphs.is_empty()),
        || {
            signal(if recent_glyphs.is_empty() {
                "smileys"
            } else {
                "recent"
            })
        },
    );
    let category = group.get();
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
    let inset = || {
        Modifier::new()
            .fill_max_width()
            .padding_values(pad_hv(theme::spacing::MD, Dp::ZERO))
    };
    let mut rows = vec![Box(inset()).child(field)];
    let searching = !value.is_empty();
    if let Some(text_reaction) = text_reaction {
        let trimmed = value.trim().to_owned();
        if !trimmed.is_empty() {
            let label = l10n::text_with("react_with_text", &[&trimmed]);
            rows.push(Box(inset()).child(TextButton(
                Modifier::new().fill_max_width(),
                move || text_reaction(trimmed.clone()),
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
        let selected_index = categories
            .iter()
            .position(|&item| item == category)
            .unwrap_or(0);
        let tabs = categories
            .into_iter()
            .map(|category| {
                let group = group.clone();
                let label = l10n::text(category);
                Tab {
                    label_view: Some(Text(label.clone()).type_style(th.typography.label_small)),
                    label,
                    icon: None,
                    enabled: true,
                    interaction_source: None,
                    on_click: Rc::new(move || group.set_neq(category)),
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
    let category_state = remember_with_key(format!("{key}:grid:{category}"), LazyGridState::new);
    let search_state = remember_with_key(format!("{key}:results:{value}"), LazyGridState::new);
    let glyphs: Vec<String> = if searching {
        remember_with_key(format!("{key}:matches:{value}"), || search(&value))
            .iter()
            .map(|entry| entry.glyph.to_string())
            .collect()
    } else if category == "recent" {
        recent_glyphs
    } else {
        ENTRIES
            .iter()
            .filter(|entry| entry.category == category)
            .map(|entry| entry.glyph.to_string())
            .collect()
    };
    if glyphs.is_empty() {
        rows.push(
            Text(l10n::text("search_no_results"))
                .type_style(th.typography.body_medium)
                .color(th.on_surface_variant)
                .modifier(Modifier::new().padding(theme::spacing::MD)),
        );
    } else {
        let columns = remember_with_key(format!("{key}:columns"), || signal(1usize));
        let count = columns.get();
        let padding = repose_core::PaddingValues {
            left: theme::spacing::MD,
            right: theme::spacing::MD,
            top: theme::spacing::SM,
            bottom: theme::spacing::XL,
        };
        let height = Dp((48.0 * glyphs.len().div_ceil(count) as f32
            + padding.top.0
            + padding.bottom.0)
            .min(360.0));
        let state = if searching {
            search_state
        } else {
            category_state
        };
        let margin = theme::spacing::MD.to_px().0.round() * 2.0;
        let minimum = Dp(48.0).to_px().0.round().max(1.0);
        rows.push(LazyVerticalGrid(
            count,
            glyphs,
            48.0,
            move |glyph, _| {
                let choose = choose.clone();
                let glyph_click = glyph.clone();
                let long = on_long_click.clone();
                let glyph_long = glyph.clone();
                let tile = Modifier::new()
                    .fill_max_width()
                    .height(Dp(48.0))
                    .align_items(AlignItems::CENTER)
                    .justify_content(JustifyContent::CENTER);
                let click = move || choose(glyph_click.clone());
                let tile = super::scheduled::send_later_click(tile, click, move || {
                    long(glyph_long.clone())
                });
                Box(tile).child(Text(glyph).size(Sp(24.0)).text_align(TextAlign::Center))
            },
            LazyGridConfig {
                state,
                modifier: Modifier::new()
                    .fill_max_width()
                    .height(height)
                    .flex_shrink(1.0)
                    .on_size_changed(move |size| {
                        columns.set_neq((((size.x - margin) / minimum) as usize).max(1))
                    }),
                content_padding: padding,
                ..Default::default()
            },
        ));
    }
    Column(Modifier::new().fill_max_width()).with_children(rows)
}
