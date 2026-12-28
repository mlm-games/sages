use repose_core::PaddingValues;
use repose_core::TextAlign;
use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::*;
use repose_ui::anim_ext::{
    AnimatedVisibility, AnimatedVisibilityConfig, EnterTransition, ExitTransition,
};
use repose_ui::*;
use sages_core::{AttachmentKind, MessageEvent};
use std::cell::RefCell;
use std::rc::Rc;

use super::layout::*;
use crate::{
    components::format,
    l10n,
    store::{Command, Store},
    symbols::Symbols,
    theme,
};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    Images,
    Videos,
    Files,
    Links,
}

fn media_kind(e: &MessageEvent) -> Option<AttachmentKind> {
    e.attachment.as_ref().map(|a| a.kind)
}

fn thumb(store: &Store, event: &MessageEvent, blocked: bool) -> Option<repose_core::ImageHandle> {
    if blocked {
        return None;
    }
    event
        .attachment
        .as_ref()
        .and_then(|attachment| store.attachment_image(attachment, 320, true))
}

fn sender_localpart(sender: &str) -> String {
    sender
        .trim()
        .strip_prefix('@')
        .unwrap_or(sender.trim())
        .split(':')
        .next()
        .unwrap_or(sender.trim())
        .to_string()
}

fn clean_url(raw: &str) -> &str {
    let mut url = raw;
    loop {
        match url.chars().last() {
            Some(c) if matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '\'') => {
                url = &url[..url.len() - 1];
            }
            Some(')') if url.matches(')').count() > url.matches('(').count() => {
                url = &url[..url.len() - 1];
            }
            Some(']') if url.matches(']').count() > url.matches('[').count() => {
                url = &url[..url.len() - 1];
            }
            _ => break,
        }
    }
    url
}

fn find_urls(body: &str) -> Vec<String> {
    let mut urls = Vec::new();
    let mut index = 0;
    while index < body.len() {
        let rest = &body[index..];
        let start = if rest.starts_with("https://") || rest.starts_with("http://") {
            Some(index)
        } else {
            None
        };
        if let Some(start) = start {
            let mut end = start;
            while end < body.len() {
                let c = body[end..].chars().next().unwrap();
                if c.is_whitespace()
                    || matches!(
                        c,
                        '<' | '>' | '"' | '\'' | '{' | '}' | '|' | '\\' | '^' | '`' | '[' | ']'
                    )
                {
                    break;
                }
                end += c.len_utf8();
            }
            let cleaned = clean_url(&body[start..end]);
            let scheme_len = if cleaned.starts_with("https://") {
                8
            } else {
                7
            };
            if cleaned.len() > scheme_len {
                urls.push(cleaned.to_string());
            }
            index = end.max(start + 1);
        } else {
            index += rest.chars().next().unwrap().len_utf8();
        }
    }
    urls
}

struct ExtractedLink {
    url: String,
    sender: String,
}

fn extract_links(events: &[MessageEvent]) -> Vec<ExtractedLink> {
    let mut out: Vec<ExtractedLink> = Vec::new();
    for event in events.iter().rev() {
        if event.attachment.is_some() {
            continue;
        }
        for url in find_urls(&event.body) {
            if !out.iter().any(|link| link.url == url) {
                out.push(ExtractedLink {
                    url,
                    sender: event.sender.clone(),
                });
            }
        }
    }
    out
}

fn empty_tab(icon: repose_material::Symbol, text: String) -> View {
    Center(Modifier::new().fill_max_size()).child(
        Column(Modifier::new().align_items(AlignItems::CENTER)).child((
            Icon(icon).size(Sp(48.0)).color(theme().on_surface_variant),
            Space(Modifier::new().height(Dp(12.0))),
            Text(text)
                .type_style(theme().typography.body_medium)
                .color(theme().on_surface_variant)
                .text_align(TextAlign::Center),
        )),
    )
}

/// Footer that pulls the next page of gallery events, shown while the last page
/// came back full.
fn load_more(store: &Rc<Store>, room_id: &str) -> Option<View> {
    if !store.media_gallery_has_more.get() || store.media_gallery_loading.get() {
        return None;
    }
    let store = store.clone();
    let room_id = room_id.to_string();
    Some(
        Center(Modifier::new().fill_max_width().padding(Dp(12.0))).child(Button(
            Modifier::new(),
            move || {
                store.media_gallery_loading.set(true);
                let limit =
                    store.media_gallery_events.get().len() + crate::store::MEDIA_GALLERY_PAGE;
                let _ = store.commands.send(Command::LoadMediaGallery {
                    room_id: room_id.clone(),
                    limit,
                });
            },
            ButtonConfig::default(),
            || Text(l10n::text("load_more")),
        )),
    )
}

/// The grid a tab renders: adaptive square tiles for media, rows for files.
struct GalleryDerived {
    links: Rc<Vec<ExtractedLink>>,
    counts: [usize; 4],
    filtered: Rc<Vec<MessageEvent>>,
    grouped: Rc<Vec<(String, Rc<Vec<MessageEvent>>, AttachmentKind)>>,
}

enum GridBody {
    MonthTiles(Vec<MessageEvent>, AttachmentKind),
    Files,
    Links,
}

fn month_label(timestamp_ms: u64) -> String {
    crate::components::format::local_from_epoch_ms(timestamp_ms as i64)
        .map(|time| time.format("%B %Y").to_string())
        .unwrap_or_default()
}

fn gallery_grid_items(events: Vec<MessageEvent>) -> Vec<GridBody> {
    let mut sorted = events;
    sorted.sort_by_key(|event| std::cmp::Reverse(event.timestamp_ms));
    let mut groups: Vec<(String, AttachmentKind, Vec<MessageEvent>)> = Vec::new();
    for event in sorted {
        let Some(kind) = media_kind(&event) else {
            continue;
        };
        let kind = match kind {
            AttachmentKind::Image => AttachmentKind::Image,
            AttachmentKind::Video | AttachmentKind::Audio => AttachmentKind::Video,
            _ => continue,
        };
        let month = month_label(event.timestamp_ms);
        if let Some((_, _, list)) = groups
            .iter_mut()
            .find(|(label, k, _)| *label == month && *k == kind)
        {
            list.push(event);
        } else {
            groups.push((month, kind, vec![event]));
        }
    }
    groups
        .into_iter()
        .map(|(_, kind, events)| GridBody::MonthTiles(events, kind))
        .collect()
}

fn media_tile_size(width: Dp, min: Dp) -> Dp {
    let spacing = 2.0;
    let cols = ((width.0 + spacing) / (min.0 + spacing)).floor().max(1.0);
    Dp(((width.0 - spacing * (cols - 1.0)) / cols).max(0.0))
}

fn month_tiles(
    store: &Rc<Store>,
    selected: &Rc<Signal<Vec<String>>>,
    events: &[MessageEvent],
    kind: Option<AttachmentKind>,
    tile: Dp,
    blocked: bool,
) -> View {
    let th = theme();
    let shape = Dp(4.0);
    let selection_mode = !selected.get().is_empty();
    let mut children = Vec::new();
    for event in events {
        let is_sel = selected.get().contains(&event.item_id);
        let selected2 = selected.clone();
        let viewer_store = store.clone();
        let id = event.item_id.clone();
        let is_image = kind.is_some_and(|k| k == AttachmentKind::Image);
        let handle = thumb(store, event, blocked);
        let image = match handle {
            Some(h) => {
                Image(Modifier::new().fill_max_size(), h).image_fit(repose_core::ImageFit::Cover)
            }
            None => Box(Modifier::new()
                .fill_max_size()
                .background(th.surface_container_low)
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(
                Icon(if kind == Some(AttachmentKind::Video) {
                    Symbols::video_file
                } else {
                    Symbols::image
                })
                .size(Sp(32.0))
                .color(th.on_surface_variant),
            ),
        };
        let mut cell = Vec::new();
        if kind == Some(AttachmentKind::Video) {
            cell.push(
                Box(Modifier::new()
                    .absolute()
                    .align_self(AlignSelf::CENTER)
                    .align_items(AlignItems::CENTER)
                    .justify_content(JustifyContent::CENTER))
                .child(
                    Center(
                        Modifier::new()
                            .size(Dp(32.0), Dp(32.0))
                            .clip_rounded(Dp(16.0))
                            .background(th.on_surface.with_alpha_f32(0.6)),
                    )
                    .child(
                        Icon(Symbols::play_arrow_filled)
                            .size(Sp(20.0))
                            .color(th.surface),
                    ),
                ),
            );
            if let Some(duration) = event.attachment.as_ref().and_then(|a| a.duration_ms) {
                cell.push(
                    Box(Modifier::new()
                        .absolute()
                        .offset_right(Dp(4.0))
                        .offset_bottom(Dp(4.0)))
                    .child(
                        Box(Modifier::new()
                            .clip_rounded(Dp(4.0))
                            .background(th.on_surface.with_alpha_f32(0.7))
                            .padding_values(PaddingValues {
                                left: Dp(4.0),
                                right: Dp(4.0),
                                top: Dp(2.0),
                                bottom: Dp(2.0),
                            }))
                        .child(
                            Text(format::format_duration(duration))
                                .type_style(th.typography.label_small)
                                .color(th.surface),
                        ),
                    ),
                );
            }
        }
        if selection_mode {
            let badge_bg = if is_sel {
                th.primary
            } else {
                th.surface_container_low
            };
            cell.push(Surface(
                SurfaceConfig {
                    modifier: Modifier::new()
                        .absolute()
                        .offset_right(Dp(6.0))
                        .offset_top(Dp(6.0))
                        .size(Dp(24.0), Dp(24.0)),
                    shape_radius: Dp(12.0),
                    color: badge_bg,
                    shadow_elevation: Dp(2.0),
                    ..Default::default()
                },
                move || {
                    Center(Modifier::new().fill_max_size()).child(if is_sel {
                        Icon(Symbols::check).size(Sp(16.0)).color(th.on_primary)
                    } else {
                        Box(Modifier::new())
                    })
                },
            ));
        }
        if is_sel {
            cell.push(Box(Modifier::new()
                .fill_max_size()
                .background(th.primary_container)));
        }
        let download = event
            .attachment
            .as_ref()
            .and_then(|att| store.attachment_downloads.get().get(&att.mxc_uri).copied());
        if download.is_some() {
            cell.push(crate::components::core::download_overlay(download, false));
        }
        let download_store = store.clone();
        let attachment = event.attachment.clone();
        let long_selected = selected.clone();
        let long_id = id.clone();
        children.push(
            Box(Modifier::new()
                .width(tile)
                .height(tile)
                .clip_rounded(shape)
                .background(th.surface_container_low)
                .clickable()
                .on_click(move || {
                    if selection_mode {
                        let mut ids = selected2.get();
                        if ids.contains(&id) {
                            ids.retain(|x| x != &id)
                        } else {
                            ids.push(id.clone())
                        }
                        selected2.set(ids);
                    } else if is_image {
                        selected2.set(Vec::new());
                        viewer_store.viewer_event_id.set(Some(id.clone()));
                    } else if let Some(att) = &attachment {
                        let _ = download_store.commands.send(Command::DownloadAttachment {
                            key: att.mxc_uri.clone(),
                            attachment: att.clone(),
                            destination: crate::store::AttachmentDownload::reveal(att),
                        });
                    }
                })
                .on_long_click(move || {
                    long_selected.set(vec![long_id.clone()]);
                }))
            .child(ZStack(Modifier::new().fill_max_size()).child((image, cell))),
        );
    }
    FlowRow(
        Modifier::new()
            .fill_max_width()
            .gap(Dp(2.0))
            .row_gap(Dp(2.0)),
        Default::default(),
    )
    .with_children(children)
}

pub fn media_gallery_screen(store: Rc<Store>, room_id: String) -> View {
    let events = store.media_gallery_events.get();
    let selected = remember_with_key(format!("gallery:selected:{room_id}"), || {
        signal(Vec::<String>::new())
    });
    let tab = remember_with_key("gallery:tab", || signal(0usize));
    let current = tab.get();
    let tab_values = [Tab::Images, Tab::Videos, Tab::Files, Tab::Links];
    let chosen = tab_values[current];
    let selection = selected.get();
    let derived_cache = remember_with_key(format!("gallery:derived:{room_id}"), || {
        std::cell::RefCell::new(None::<(Rc<Vec<MessageEvent>>, Tab, Rc<GalleryDerived>)>)
    });
    let derived = {
        let mut slot = derived_cache.borrow_mut();
        let hit = slot
            .as_ref()
            .is_some_and(|(source, tab, _)| Rc::ptr_eq(source, &events) && *tab == chosen);
        if hit {
            slot.as_ref().unwrap().2.clone()
        } else {
            let links = extract_links(&events);
            let counts = [
                events
                    .iter()
                    .filter(|e| media_kind(e) == Some(AttachmentKind::Image))
                    .count(),
                events
                    .iter()
                    .filter(|e| media_kind(e) == Some(AttachmentKind::Video))
                    .count(),
                events
                    .iter()
                    .filter(|e| media_kind(e) == Some(AttachmentKind::File))
                    .count(),
                links.len(),
            ];
            let filtered: Vec<MessageEvent> = events
                .iter()
                .filter(|e| match chosen {
                    Tab::Images => media_kind(e) == Some(AttachmentKind::Image),
                    Tab::Videos => media_kind(e) == Some(AttachmentKind::Video),
                    Tab::Files => media_kind(e) == Some(AttachmentKind::File),
                    Tab::Links => {
                        e.attachment.is_none()
                            && (e.body.contains("http://") || e.body.contains("https://"))
                    }
                })
                .cloned()
                .collect();
            let grouped: Vec<(String, Rc<Vec<MessageEvent>>, AttachmentKind)> =
                gallery_grid_items(filtered.clone())
                    .into_iter()
                    .map(|body| match body {
                        GridBody::MonthTiles(events, kind) => {
                            let month = events
                                .first()
                                .map(|event| month_label(event.timestamp_ms))
                                .unwrap_or_default();
                            (month, Rc::new(events), kind)
                        }
                        GridBody::Files | GridBody::Links => {
                            (String::new(), Rc::new(Vec::new()), AttachmentKind::File)
                        }
                    })
                    .filter(|(_, events, _)| !events.is_empty())
                    .collect();
            let built = Rc::new(GalleryDerived {
                links: Rc::new(links),
                counts,
                filtered: Rc::new(filtered),
                grouped: Rc::new(grouped),
            });
            *slot = Some((events.clone(), chosen, built.clone()));
            built
        }
    };
    let links = derived.links.clone();
    let counts = derived.counts;
    let tab_labels = [
        "media_tab_images",
        "media_tab_videos",
        "media_tab_files",
        "media_tab_links",
    ];
    let tab_view = super::layout::surface_tabs_with(
        current,
        tab_values
            .iter()
            .enumerate()
            .map(|(i, _t)| {
                (
                    l10n::text_with(
                        "media_tab_count",
                        &[&l10n::text(tab_labels[i]), &counts[i].to_string()],
                    ),
                    None,
                )
            })
            .collect(),
        {
            let t = tab.clone();
            move |i| t.set(i)
        },
        SecondaryTabRow,
        TabRowConfig {
            divider: Some(Box(Modifier::new())),
            ..Default::default()
        },
    );
    let filtered = derived.filtered.clone();
    let shows_thumbnails = matches!(chosen, Tab::Images | Tab::Videos);
    let previews_enabled =
        remember_with_key(format!("gallery:previews-on:{room_id}"), || signal(false));
    let previews_blocked = store.settings.get().media_previews
        == crate::settings::MediaPreviewsMode::Off
        && !previews_enabled.get();
    let blocked_last = remember_with_key("gallery:blocked-banner-shown", || {
        RefCell::new(None::<View>)
    });
    let gallery_loading = store.media_gallery_loading.get();
    let grouped = derived.grouped.clone();
    let grid_store = store.clone();
    let grid_selected = selected.clone();
    let body: View = if shows_thumbnails {
        if grouped.is_empty() {
            if gallery_loading {
                Center(Modifier::new().fill_max_size())
                    .child(LoadingIndicator(None, Default::default()))
            } else if let Some(load) = load_more(&store, &room_id) {
                // The page was full but held no media: offer the next one.
                Center(Modifier::new().fill_max_size()).child(load)
            } else {
                empty_tab(Symbols::image, l10n::text("no_media_found"))
            }
        } else {
            let grid_room = room_id.clone();
            BoxWithConstraints(Modifier::new().fill_max_size(), move |bounds| {
                let grid = BoxWithConstraints(
                    Modifier::new().fill_max_width().max_width(bounds.max_width),
                    {
                        let grouped = grouped.clone();
                        let grid_store = grid_store.clone();
                        let grid_selected = grid_selected.clone();
                        let grid_room = grid_room.clone();
                        move |row| {
                            let tile =
                                media_tile_size(Dp((row.max_width.0 - 16.0).max(0.0)), Dp(110.0));
                            let mut children = Vec::new();
                            for (month, events, kind) in grouped.iter() {
                                let month_text = month.clone();
                                children.push(Surface(
                                    SurfaceConfig {
                                        color: theme().surface,
                                        modifier: Modifier::new().fill_max_width().padding_values(
                                            crate::components::core::pad_v(theme::spacing::SM),
                                        ),
                                        ..Default::default()
                                    },
                                    move || {
                                        Text(month_text.clone())
                                            .type_style(theme().typography.title_small)
                                            .color(theme().on_surface_variant)
                                            .modifier(Modifier::new().padding_values(
                                                crate::components::core::pad_hv(
                                                    theme::spacing::SM,
                                                    theme::spacing::XS,
                                                ),
                                            ))
                                    },
                                ));
                                children.push(month_tiles(
                                    &grid_store,
                                    &grid_selected,
                                    events.as_slice(),
                                    Some(*kind),
                                    tile,
                                    previews_blocked,
                                ));
                            }
                            scrolling(
                                &format!("gallery:grid:{grid_room}"),
                                Column(
                                    Modifier::new()
                                        .fill_max_width()
                                        .padding(Dp(8.0))
                                        .gap(Dp(2.0)),
                                )
                                .with_children(children),
                            )
                        }
                    },
                );
                Box(Modifier::new().fill_max_size()).child(grid)
            })
        }
    } else if chosen == Tab::Links {
        if links.is_empty() {
            if gallery_loading {
                Center(Modifier::new().fill_max_size())
                    .child(CircularProgressIndicator(None, Default::default()))
            } else if let Some(load) = load_more(&store, &room_id) {
                Center(Modifier::new().fill_max_size()).child(load)
            } else {
                empty_tab(Symbols::link, l10n::text("no_links_found"))
            }
        } else {
            let mut items = Vec::new();
            for link in links.iter() {
                let url = link.url.clone();
                items.push(ElevatedCard(
                    CardConfig {
                        modifier: Modifier::new().fill_max_width(),
                        ..Default::default()
                    },
                    move || {
                        let th = theme();
                        Row(Modifier::new()
                            .fill_max_width()
                            .padding(Dp(12.0))
                            .gap(Dp(12.0))
                            .align_items(AlignItems::CENTER)
                            .indication(repose_material::ripple::ripple(
                                repose_material::ripple::RippleConfig::default(),
                            ))
                            .clickable()
                            .on_click({
                                let url = url.clone();
                                move || {
                                    let _ = crate::platform::open_url(&url);
                                }
                            }))
                        .child((
                            Surface(
                                SurfaceConfig {
                                    modifier: Modifier::new().size(Dp(44.0), Dp(44.0)),
                                    shape_radius: th.shapes.small,
                                    color: th.tertiary_container,
                                    ..Default::default()
                                },
                                move || {
                                    Center(Modifier::new().fill_max_size()).child(
                                        Icon(Symbols::link)
                                            .size(Sp(24.0))
                                            .color(th.on_tertiary_container),
                                    )
                                },
                            ),
                            Column(Modifier::new().weight(1.0).min_width(Dp::ZERO)).child((
                                Text(link.url.clone())
                                    .type_style(th.typography.body_medium)
                                    .color(th.primary)
                                    .max_lines(2)
                                    .overflow_ellipsize(),
                                Text(sender_localpart(&link.sender))
                                    .type_style(th.typography.body_small)
                                    .color(th.on_surface_variant)
                                    .max_lines(1)
                                    .overflow_ellipsize(),
                            )),
                            Icon(Symbols::open_in_new)
                                .size(Sp(18.0))
                                .color(th.on_surface_variant),
                        ))
                    },
                ));
            }
            scrolling(
                "gallery:links",
                Column(
                    Modifier::new()
                        .fill_max_width()
                        .padding(Dp(12.0))
                        .gap(theme::spacing::SM),
                )
                .with_children(items),
            )
        }
    } else {
        if filtered.is_empty() {
            if gallery_loading {
                Center(Modifier::new().fill_max_size())
                    .child(CircularWavyProgressIndicator(None, Default::default()))
            } else if let Some(load) = load_more(&store, &room_id) {
                Center(Modifier::new().fill_max_size()).child(load)
            } else {
                empty_tab(Symbols::folder, l10n::text("no_files_found"))
            }
        } else {
            let selection_mode = !selection.is_empty();
            let mut items = Vec::new();
            for e in filtered.iter() {
                let Some(att) = e.attachment.clone() else {
                    continue;
                };
                let is_sel = selection.contains(&e.item_id);
                let headline = if e.body.trim().is_empty() {
                    l10n::text("file")
                } else {
                    e.body.clone()
                };
                let sender = sender_localpart(&e.sender);
                let size_text = att.size_bytes.map(format::format_bytes);
                let selected_list = selected.clone();
                let id = e.item_id.clone();
                let open_store = store.clone();
                let download_store = store.clone();
                let download_key = att.mxc_uri.clone();
                let long_selected = selected.clone();
                let long_id = e.item_id.clone();
                let row_att = att.clone();
                let th = theme();
                items.push(ElevatedCard(
                    CardConfig {
                        modifier: Modifier::new().fill_max_width(),
                        shape_radius: th.shapes.medium,
                        border: is_sel.then_some((Dp(2.0), th.primary)),
                        ..Default::default()
                    },
                    move || {
                        let th = theme();
                        let mut row_children: Vec<View> = Vec::new();
                        if selection_mode {
                            let toggle = selected_list.clone();
                            let toggle_id = id.clone();
                            row_children.push(Checkbox(
                                is_sel,
                                move |_| {
                                    let mut ids = toggle.get();
                                    if ids.contains(&toggle_id) {
                                        ids.retain(|x| x != &toggle_id)
                                    } else {
                                        ids.push(toggle_id.clone())
                                    }
                                    toggle.set(ids);
                                },
                                CheckboxConfig::default(),
                            ));
                        }
                        row_children.push(Surface(
                            SurfaceConfig {
                                modifier: Modifier::new().size(Dp(44.0), Dp(44.0)).flex_shrink(0.0),
                                shape_radius: th.shapes.small,
                                color: th.primary_container,
                                ..Default::default()
                            },
                            move || {
                                Center(Modifier::new().fill_max_size()).child(
                                    Icon(Symbols::description)
                                        .size(Sp(24.0))
                                        .color(th.on_primary_container),
                                )
                            },
                        ));
                        let mut texts: Vec<View> = vec![
                            Text(headline.clone())
                                .type_style(th.typography.body_medium)
                                .max_lines(1)
                                .overflow_ellipsize(),
                        ];
                        let mut sub: Vec<View> = vec![
                            Text(sender.clone())
                                .type_style(th.typography.body_small)
                                .color(th.on_surface_variant)
                                .max_lines(1)
                                .overflow_ellipsize(),
                        ];
                        if let Some(size) = &size_text {
                            sub.push(
                                Text(size.clone())
                                    .type_style(th.typography.body_small)
                                    .color(th.on_surface_variant),
                            );
                        }
                        texts.push(
                            Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER))
                                .with_children(sub),
                        );
                        row_children.push(
                            Column(Modifier::new().weight(1.0).min_width(Dp::ZERO))
                                .with_children(texts),
                        );
                        if !selection_mode {
                            row_children
                                .push(Icon(Symbols::download).size(Sp(20.0)).color(th.primary));
                        }
                        let row = Row(Modifier::new()
                            .fill_max_width()
                            .padding(Dp(12.0))
                            .gap(Dp(12.0))
                            .align_items(AlignItems::CENTER)
                            .indication(repose_material::ripple::ripple(
                                repose_material::ripple::RippleConfig::default(),
                            ))
                            .clickable()
                            .on_click({
                                let selected_list = selected_list.clone();
                                let id = id.clone();
                                let open_store = open_store.clone();
                                let row_att = row_att.clone();
                                move || {
                                    if selection_mode {
                                        let mut ids = selected_list.get();
                                        if ids.contains(&id) {
                                            ids.retain(|x| x != &id)
                                        } else {
                                            ids.push(id.clone())
                                        }
                                        selected_list.set(ids);
                                    } else {
                                        let _ =
                                            open_store.commands.send(Command::DownloadAttachment {
                                                key: row_att.mxc_uri.clone(),
                                                attachment: row_att.clone(),
                                                destination:
                                                    crate::store::AttachmentDownload::reveal(
                                                        &row_att,
                                                    ),
                                            });
                                    }
                                }
                            })
                            .on_long_click(move || {
                                long_selected.set(vec![long_id.clone()]);
                            }))
                        .with_children(row_children);
                        let download = download_store
                            .attachment_downloads
                            .get()
                            .get(&download_key)
                            .copied();
                        if download.is_some() {
                            ZStack(Modifier::new().fill_max_width()).child((
                                row,
                                crate::components::core::download_overlay(download, true),
                            ))
                        } else {
                            row
                        }
                    },
                ));
            }
            scrolling(
                "gallery:files",
                Column(
                    Modifier::new()
                        .fill_max_width()
                        .padding(Dp(12.0))
                        .gap(theme::spacing::SM),
                )
                .with_children(items),
            )
        }
    };
    let action_button = |icon, label: String, click: Rc<dyn Fn()>| {
        TextButton(
            Modifier::new(),
            move || click(),
            ButtonConfig {
                content_padding: Some(ButtonDefaults::CONTENT_PADDING),
                ..Default::default()
            },
            move || {
                Column(Modifier::new().align_items(AlignItems::CENTER)).child((
                    Icon(icon).size(Sp(24.0)),
                    Text(label)
                        .type_style(theme().typography.label_small)
                        .single_line(),
                ))
            },
        )
    };
    let mut bar_actions = vec![];
    {
        let share_store = store.clone();
        let share_ids = selected.clone();
        bar_actions.push(action_button(
            Symbols::share,
            l10n::text("share"),
            Rc::new(move || {
                let ids = share_ids.get();
                let mut shared = false;
                let gallery_events = share_store.media_gallery_events.get();
                for event in gallery_events.iter().filter(|e| ids.contains(&e.item_id)) {
                    if let Some(att) = &event.attachment {
                        let _ = share_store.commands.send(Command::DownloadAttachment {
                            key: att.mxc_uri.clone(),
                            attachment: att.clone(),
                            destination: crate::store::AttachmentDownload::Share(
                                att.mime
                                    .clone()
                                    .unwrap_or_else(|| "application/octet-stream".to_owned()),
                            ),
                        });
                        shared = true;
                    }
                }
                if shared {
                    share_ids.set(Vec::new());
                } else {
                    crate::app::show_snackbar(l10n::text("failed_to_prepare_files_for_sharing"));
                }
            }),
        ));
        let forward_store = store.clone();
        let forward_ids = selected.clone();
        let forward_room = room_id.clone();
        bar_actions.push(action_button(
            Symbols::forward,
            l10n::text("forward"),
            Rc::new(move || {
                let selected = forward_ids.get();
                let gallery_events = forward_store.media_gallery_events.get();
                let ids: Vec<_> = gallery_events
                    .iter()
                    .filter(|event| selected.contains(&event.item_id) && !event.event_id.is_empty())
                    .map(|event| event.event_id.clone())
                    .collect();
                if !ids.is_empty() {
                    forward_store.push_route(crate::store::Route::ForwardPicker {
                        room_id: forward_room.clone(),
                        event_ids: ids,
                    });
                    forward_ids.set(Vec::new());
                }
            }),
        ));
        let download_store = store.clone();
        let download_ids = selected.clone();
        bar_actions.push(action_button(
            Symbols::download,
            l10n::text("download"),
            Rc::new(move || {
                let ids = download_ids.get();
                let mut count = 0u64;
                for event in download_store
                    .media_gallery_events
                    .get()
                    .iter()
                    .filter(|e| ids.contains(&e.item_id))
                {
                    if let Some(att) = &event.attachment {
                        count += 1;
                        let _ = download_store.commands.send(Command::DownloadAttachment {
                            key: att.mxc_uri.clone(),
                            attachment: att.clone(),
                            destination: crate::store::AttachmentDownload::reveal(att),
                        });
                    }
                }
                crate::app::show_snackbar(l10n::text_count("downloaded_n_files", count));
                download_ids.set(Vec::new());
            }),
        ));
    }
    let bar = if selection.is_empty() {
        toolbar_with_colors(
            &store,
            l10n::text("media_files"),
            vec![],
            screen_app_bar_colors(),
        )
    } else {
        TopAppBar(
            Text(l10n::text_count("n_selected", selection.len() as u64)),
            None,
            Some(crate::components::core::icon_button(Symbols::close, {
                let s = selected.clone();
                move || s.set(Vec::new())
            })),
            vec![crate::components::core::icon_button(Symbols::select_all, {
                let s = selected.clone();
                let all_ids: Vec<String> = if chosen == Tab::Links {
                    Vec::new()
                } else {
                    filtered
                        .iter()
                        .filter(|e| !e.event_id.is_empty())
                        .map(|e| e.item_id.clone())
                        .collect()
                };
                move || {
                    let mut next = s.get();
                    for id in &all_ids {
                        if !next.contains(id) {
                            next.push(id.clone());
                        }
                    }
                    s.set(next);
                }
            })],
            TopAppBarConfig {
                colors: TopAppBarColors {
                    container_color: theme().primary_container,
                    scrolled_container_color: theme().primary_container,
                    ..TopAppBarColors::default()
                },
                ..Default::default()
            },
        )
    };
    let action_bar = AnimatedVisibility(
        !selection.is_empty(),
        Surface(
            SurfaceConfig {
                modifier: Modifier::new().fill_max_width(),
                color: theme().surface_container,
                tonal_elevation: Dp(3.0),
                shape_radius: Dp::ZERO,
                ..Default::default()
            },
            move || {
                Row(Modifier::new()
                    .fill_max_width()
                    .padding(Dp(8.0))
                    .justify_content(JustifyContent::SPACE_EVENLY))
                .with_children(bar_actions)
            },
        ),
        AnimatedVisibilityConfig {
            key: "gallery:selection-actions".into(),
            enter: if repose_core::animation::reduce_motion() {
                EnterTransition::fade_in()
            } else {
                EnterTransition::slide_in_vertically(1.0)
            },
            exit: if repose_core::animation::reduce_motion() {
                ExitTransition::fade_out()
            } else {
                ExitTransition::slide_out_vertically(1.0)
            },
            ..Default::default()
        },
    );
    ZStack(Modifier::new().fill_max_size()).with_children(vec![
        screen_page(
            bar,
            Column(Modifier::new().fill_max_size()).with_children({
                let mut parts = vec![tab_view];
                let blocked_banner = (previews_blocked && shows_thumbnails && !gallery_loading)
                    .then(|| {
                        let enable = previews_enabled.clone();
                        Surface(
                            SurfaceConfig {
                                color: theme().secondary_container,
                                content_color: Some(theme().on_secondary_container),
                                modifier: Modifier::new().fill_max_width(),
                                ..Default::default()
                            },
                            move || {
                                let th = theme();
                                Row(Modifier::new()
                                    .fill_max_width()
                                    .padding_values(crate::components::core::pad_hv(
                                        theme::spacing::MD,
                                        theme::spacing::SM,
                                    ))
                                    .gap(theme::spacing::MD)
                                    .align_items(AlignItems::CENTER))
                                .child((
                                    Icon(Symbols::visibility_off).size(Sp(24.0)),
                                    Column(Modifier::new().weight(1.0).min_width(Dp::ZERO)).child(
                                        (
                                            Text(l10n::text("media_previews_blocked"))
                                                .type_style(th.typography.body_medium),
                                            Text(l10n::text("media_previews_blocked_description"))
                                                .type_style(th.typography.body_small),
                                        ),
                                    ),
                                    TextButton(
                                        Modifier::new(),
                                        move || enable.set(true),
                                        Default::default(),
                                        || Text(l10n::text("load_previews")),
                                    ),
                                ))
                            },
                        )
                    });
                if let Some(banner) = &blocked_banner {
                    *blocked_last.borrow_mut() = Some(banner.clone());
                }
                let previous_banner = blocked_last.borrow().clone();
                if let Some(view) = previous_banner {
                    parts.push(AnimatedVisibility(
                        blocked_banner.is_some(),
                        view,
                        AnimatedVisibilityConfig::with_key("gallery:blocked-banner"),
                    ));
                }
                parts.push(Box(Modifier::new().fill_max_width().weight(1.0)).child(body));
                if let Some(footer) = load_more(&store, &room_id) {
                    parts.push(footer);
                }
                parts
            }),
            Some(action_bar),
        ),
        crate::components::image_viewer::image_viewer(
            store.clone(),
            if store.viewer_event_id.get().is_some() {
                filtered.clone()
            } else {
                Rc::new(Vec::new())
            },
        ),
    ])
}
