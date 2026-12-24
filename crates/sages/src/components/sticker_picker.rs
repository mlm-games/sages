use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    hash::{Hash, Hasher},
    rc::Rc,
};
use web_time::Duration;

use repose_core::{PaddingValues, prelude::*};
use repose_material::Icon;
use repose_material::material3::{
    CircularProgressIndicator, IconButton, IconButtonConfig, ModalBottomSheet, OutlinedTextField,
    OutlinedTextFieldConfig, SheetState, TextButton,
};
use repose_ui::*;
use sages_core::{ImagePackImageEntry, ImagePackSummary};

use crate::l10n;
use crate::request::Request;
use crate::store::{Command, Store};
use crate::symbols::Symbols;
use crate::theme;

fn sticker_pack(pack: &ImagePackSummary) -> bool {
    pack.usage.is_empty() || pack.usage.iter().any(|usage| usage == "sticker")
}

#[derive(Default)]
struct Discovery {
    request: Request<Vec<ImagePackSummary>>,
    packs: RefCell<Option<Rc<Vec<ImagePackSummary>>>>,
}

impl Discovery {
    fn load(&self, store: &Store) {
        if !self.request.pending() {
            let refresh = self.packs.borrow().is_some();
            self.request.start(store, move |core| async move {
                core.list_all_image_packs(refresh).await
            });
        }
    }

    fn results(&self, store: &Store) -> Option<Rc<Vec<ImagePackSummary>>> {
        if let Some(result) = self.request.take() {
            let first = self.packs.borrow().is_none();
            self.packs.replace(Some(result.unwrap_or_default()));
            if first {
                self.load(store);
            }
        }
        self.packs.borrow().clone()
    }
}

#[derive(Default)]
pub(crate) struct PackUpdates {
    pending: RefCell<HashMap<String, (bool, Request<()>)>>,
    applied: RefCell<HashMap<String, bool>>,
}

impl PackUpdates {
    fn start(&self, store: &Store, id: String, source: String, key: String, enabled: bool) {
        self.pending.borrow_mut().entry(id).or_insert_with(|| {
            let request = Request::new();
            request.start(store, move |core| async move {
                core.set_image_pack_enabled(source, key, enabled).await
            });
            (enabled, request)
        });
    }

    pub(crate) fn finish(&self) {
        self.pending.borrow_mut().retain(|id, (enabled, request)| {
            let Some(result) = request.take() else {
                return true;
            };
            if result.is_ok() {
                self.applied.borrow_mut().insert(id.clone(), *enabled);
                crate::app::show_snackbar(l10n::text("updated"));
            } else {
                crate::app::show_error(l10n::text("failed_to_update_sticker_pack"));
            }
            false
        });
    }

    pub(crate) fn reset(&self) {
        self.pending.borrow_mut().clear();
        self.applied.borrow_mut().clear();
    }

    fn status(&self, pack: &ImagePackSummary) -> (bool, bool) {
        if let Some((enabled, _)) = self.pending.borrow().get(&pack.pack_id) {
            return (*enabled, true);
        }
        let mut applied = self.applied.borrow_mut();
        if let Some(&enabled) = applied.get(&pack.pack_id) {
            if pack.is_global != enabled {
                return (enabled, false);
            }
            applied.remove(&pack.pack_id);
        }
        (pack.is_global, false)
    }
}

pub fn sticker_picker(
    store: Rc<Store>,
    state: Rc<SheetState>,
    room_id: String,
    thread_root_event_id: Option<String>,
) -> View {
    let sheet_key = state.key(&format!("{:?}:{room_id}", store.active_account.get()));
    let query = remember_with_key(format!("{sheet_key}:query"), || signal(String::new()));
    if !state.is_visible() {
        if !query.get().is_empty() {
            query.set(String::new());
        }
        return ModalBottomSheet(
            state,
            Modifier::new(),
            Box(Modifier::new()),
            Default::default(),
        );
    }
    let key = sheet_key;
    let discover = remember_with_key(format!("{key}:discover"), Discovery::default);
    let showing_discovery = remember_with_key(format!("{key}:mode"), || signal(false));
    let in_discovery = showing_discovery.get();
    let discovered = discover.results(&store);
    let room_packs = store.room_image_packs(&room_id);
    let active_packs = if in_discovery {
        discovered.map(Ok)
    } else {
        room_packs.clone()
    };
    let visible_ids = room_packs.as_ref().and_then(|packs| packs.as_ref().ok());
    let has_any_image = visible_ids.is_some_and(|packs| {
        packs
            .iter()
            .any(|p| sticker_pack(p) && !p.images.is_empty())
    });
    let needle = if in_discovery {
        String::new()
    } else {
        query.get().trim().to_lowercase()
    };
    let th = theme();

    let toggle = {
        let store = store.clone();
        let mode = showing_discovery.clone();
        let discover = discover.clone();
        move || {
            let open = !mode.get();
            mode.set(open);
            if open {
                discover.load(&store);
            }
        }
    };
    let mut actions = vec![TextButton(
        Modifier::new(),
        toggle,
        Default::default(),
        move || {
            Row(Modifier::new()
                .gap(theme::spacing::XS)
                .align_items(AlignItems::CENTER))
            .child((
                Icon(if in_discovery {
                    Symbols::arrow_back
                } else {
                    Symbols::travel_explore
                })
                .size(Sp(18.0)),
                Text(l10n::text(if in_discovery {
                    "sticker_picker_discover_back"
                } else {
                    "sticker_picker_discover"
                }))
                .single_line()
                .overflow_ellipsize(),
            ))
        },
    )];
    if in_discovery {
        let store = store.clone();
        let discovering = discover.request.pending();
        actions.push(
            IconButton(
                if discovering {
                    CircularProgressIndicator(
                        None,
                        repose_material::material3::CircularProgressIndicatorConfig {
                            size: Dp(16.0),
                            stroke_width: Dp(2.0),
                            ..Default::default()
                        },
                    )
                } else {
                    Icon(Symbols::refresh).size(Sp(18.0))
                },
                move || discover.load(&store),
                repose_material::material3::IconButtonConfig {
                    enabled: !discovering,
                    container_size: Some(repose_core::DpSize::new(
                        crate::theme::sizes::TOUCH_TARGET,
                        crate::theme::sizes::TOUCH_TARGET,
                    )),
                    ..Default::default()
                },
            )
            .semantics(
                Semantics::new(Role::Button)
                    .with_label(l10n::text("sticker_picker_discover_refresh")),
            ),
        );
    }

    let mut pack_views = Vec::new();
    match active_packs {
        None => pack_views.push(
            Box(Modifier::new()
                .fill_max_width()
                .height(Dp(200.0))
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(CircularProgressIndicator(None, Default::default())),
        ),
        Some(Err(message)) => pack_views.push(Text(message).color(th.error)),
        Some(Ok(packs)) => {
            let encrypted = store
                .room_profile_for(&room_id)
                .is_some_and(|room| room.is_encrypted);
            let mut sections = Vec::new();
            let any_sticker_pack = packs.iter().any(sticker_pack);
            for (index, pack) in packs
                .iter()
                .enumerate()
                .filter(|(_, pack)| sticker_pack(pack))
            {
                if in_discovery
                    && visible_ids.is_some_and(|visible| {
                        visible.iter().any(|entry| entry.pack_id == pack.pack_id)
                    })
                {
                    continue;
                }
                let filtered_images = matching_images(pack, &needle);
                if !needle.is_empty() && filtered_images.is_empty() {
                    continue;
                }
                let (enabled, updating_pack) = store.pack_updates.status(pack);
                let enable = {
                    let store = store.clone();
                    let id = pack.pack_id.clone();
                    let source = pack.source_room.clone();
                    let state_key = pack.state_key.clone();
                    move || {
                        store.pack_updates.start(
                            &store,
                            id.clone(),
                            source.clone(),
                            state_key.clone(),
                            !enabled,
                        );
                    }
                };
                let title = pack
                    .display_name
                    .clone()
                    .or_else(|| pack.source_room_name.clone())
                    .unwrap_or_else(|| pack.source_room.clone());
                let heading = Row(Modifier::new()
                    .fill_max_width()
                    .padding_values(PaddingValues {
                        top: theme::spacing::SM,
                        ..Default::default()
                    })
                    .gap(theme::spacing::SM)
                    .align_items(AlignItems::CENTER))
                .child((
                    Column(Modifier::new().weight(1.0)).child({
                        let mut lines = vec![
                            Text(title.clone())
                                .type_style(th.typography.label_medium)
                                .max_lines(1)
                                .overflow_ellipsize(),
                        ];
                        if in_discovery && pack.display_name.is_some() {
                            lines.push(
                                Text(
                                    pack.source_room_name
                                        .clone()
                                        .unwrap_or_else(|| pack.source_room.clone()),
                                )
                                .type_style(th.typography.label_small)
                                .color(th.on_surface_variant)
                                .max_lines(1)
                                .overflow_ellipsize(),
                            );
                        }
                        lines
                    }),
                    if let Some(attribution) = &pack.attribution {
                        Text(attribution.clone())
                            .type_style(th.typography.label_small)
                            .color(th.on_surface_variant)
                            .max_lines(1)
                            .overflow_ellipsize()
                            .modifier(Modifier::new().weight_with_fill(1.0, false))
                    } else {
                        Box(Modifier::new())
                    },
                    IconButton(
                        if updating_pack {
                            CircularProgressIndicator(
                                None,
                                repose_material::material3::CircularProgressIndicatorConfig {
                                    size: Dp(16.0),
                                    stroke_width: Dp(2.0),
                                    ..Default::default()
                                },
                            )
                        } else {
                            Icon(Symbols::public).size(Sp(18.0)).color(if enabled {
                                th.primary
                            } else {
                                th.on_surface_variant
                            })
                        },
                        enable,
                        repose_material::material3::IconButtonConfig {
                            enabled: !updating_pack,
                            container_size: Some(repose_core::DpSize::new(
                                crate::theme::sizes::TOUCH_TARGET,
                                crate::theme::sizes::TOUCH_TARGET,
                            )),
                            ..Default::default()
                        },
                    )
                    .semantics(Semantics::new(Role::Button).with_label(
                        l10n::text(if enabled {
                            "sticker_pack_disable_globally"
                        } else {
                            "sticker_pack_enable_globally"
                        }),
                    )),
                ));
                sections.push(PackSection {
                    index,
                    heading,
                    images: filtered_images,
                });
            }
            if !sections.is_empty() {
                let sender = store.clone();
                pack_views.push(pack_grid(
                    store.clone(),
                    format!("{key}:grid:{in_discovery}:{needle}"),
                    packs,
                    sections,
                    encrypted,
                    Dp(56.0),
                    Rc::new(move |image| {
                        let _ = sender.commands.send(Command::SendSticker {
                            room_id: room_id.clone(),
                            mxc_url: image.mxc_url.clone(),
                            body: image
                                .body
                                .clone()
                                .unwrap_or_else(|| image.shortcode.clone()),
                            info_json: image.info_json.clone(),
                            thread_root_event_id: thread_root_event_id.clone(),
                        });
                        sender.sticker_picker_open.set(false);
                    }),
                ));
            } else {
                if any_sticker_pack && !needle.is_empty() {
                    pack_views.push(
                        Box(Modifier::new()
                            .fill_max_width()
                            .height(Dp(200.0))
                            .align_items(AlignItems::CENTER)
                            .justify_content(JustifyContent::CENTER))
                        .child(
                            Text(l10n::text("search_no_results"))
                                .type_style(th.typography.body_medium)
                                .color(th.on_surface_variant),
                        ),
                    );
                } else if in_discovery {
                    pack_views.push(
                        Box(Modifier::new().fill_max_width().height(Dp(200.0))).child(
                            crate::components::core::empty_state(
                                Icon(Symbols::travel_explore)
                                    .size(Sp(64.0))
                                    .color(th.on_surface_variant.with_alpha_f32(0.6)),
                                l10n::text("sticker_picker_discover_none"),
                                None,
                                None,
                            ),
                        ),
                    );
                } else {
                    pack_views.push(
                        Box(Modifier::new().fill_max_width().height(Dp(200.0))).child(
                            crate::components::core::empty_state(
                                Icon(Symbols::collections_bookmark)
                                    .size(Sp(64.0))
                                    .color(th.on_surface_variant.with_alpha_f32(0.6)),
                                l10n::text("picker_no_sticker_packs"),
                                None,
                                None,
                            ),
                        ),
                    );
                }
            }
        }
    }
    let mut content_children = vec![
        Row(Modifier::new()
            .fill_max_width()
            .padding_values(super::core::pad_hv(theme::spacing::SM, Dp::ZERO))
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::SPACE_BETWEEN))
        .with_children(actions),
    ];
    if !in_discovery && has_any_image {
        let query_field = query.clone();
        content_children.push(OutlinedTextField(
            Modifier::new()
                .fill_max_width()
                .padding_values(crate::components::core::pad_hv(
                    theme::spacing::LG,
                    theme::spacing::SM,
                )),
            query.get(),
            move |value| query_field.set(value),
            OutlinedTextFieldConfig {
                placeholder: Some(l10n::text("picker_search_images")),
                leading_icon: Some(Icon(Symbols::search).size(Sp(24.0))),
                single_line: true,
                ..Default::default()
            },
        ));
    }
    content_children.extend(pack_views);
    let content = Column(Modifier::new().fill_max_width()).with_children(content_children);
    ModalBottomSheet(state, Modifier::new(), content, Default::default())
}

pub(super) fn matching_images(pack: &ImagePackSummary, needle: &str) -> Vec<usize> {
    pack.images
        .iter()
        .enumerate()
        .filter_map(|(i, image)| {
            (needle.is_empty()
                || image.shortcode.to_lowercase().contains(needle)
                || image
                    .body
                    .as_ref()
                    .is_some_and(|body| body.to_lowercase().contains(needle)))
            .then_some(i)
        })
        .collect()
}

pub(super) struct PackSection {
    pub index: usize,
    pub heading: View,
    pub images: Vec<usize>,
}

#[derive(Clone)]
enum PackRow {
    Heading(View),
    Images(usize, Vec<usize>),
}

pub(super) fn pack_grid(
    store: Rc<Store>,
    key: String,
    packs: Rc<Vec<ImagePackSummary>>,
    sections: Vec<PackSection>,
    encrypted: bool,
    cell: Dp,
    choose: Rc<dyn Fn(&ImagePackImageEntry)>,
) -> View {
    let columns = remember_with_key(format!("{key}:columns"), || signal(1usize));
    let count = columns.get();
    let state = remember_with_key(format!("{key}:rows"), LazyColumnState::new);
    let mut rows = Vec::new();
    let spacing = theme::spacing::SM;
    let padding = PaddingValues {
        left: theme::spacing::LG,
        right: theme::spacing::LG,
        top: spacing,
        bottom: theme::spacing::XL,
    };
    let mut height = padding.top.0 + padding.bottom.0;
    if encrypted {
        height += theme().typography.body_small.line_height.to_px().to_dp().0 + spacing.0;
        rows.push((
            String::from("notice"),
            PackRow::Heading(
                Text(l10n::text("sticker_pack_unencrypted_notice"))
                    .type_style(theme().typography.body_small)
                    .color(theme().on_surface_variant)
                    .modifier(Modifier::new().padding_values(PaddingValues {
                        bottom: spacing,
                        ..Default::default()
                    })),
            ),
        ));
    }
    for section in sections {
        let pack = &packs[section.index];
        height += if cell == Dp(56.0) {
            theme::sizes::TOUCH_TARGET.0
        } else {
            theme()
                .typography
                .label_medium
                .line_height
                .to_px()
                .to_dp()
                .0
        } + spacing.0;
        rows.push((
            format!("header:{}", pack.pack_id),
            PackRow::Heading(section.heading),
        ));
        for chunk in section.images.chunks(count) {
            height += cell.0;
            rows.push((
                format!(
                    "images:{}:{}",
                    pack.pack_id, pack.images[chunk[0]].shortcode
                ),
                PackRow::Images(section.index, chunk.to_vec()),
            ));
        }
    }
    height += rows.len().saturating_sub(1) as f32 * spacing.0;
    let margin = padding.left.to_px().0.round() + padding.right.to_px().0.round();
    let minimum = Dp(64.0).to_px().0.round().max(1.0);
    let gap = spacing.to_px().0.round();
    LazyColumn(
        rows,
        |(id, _)| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            id.hash(&mut h);
            h.finish()
        },
        move |(_, row), _| match row {
            PackRow::Heading(view) => view,
            PackRow::Images(index, images) => {
                let pack = &packs[index];
                let tiles = images
                    .into_iter()
                    .map(|i| {
                        let image = &pack.images[i];
                        let chosen = image.clone();
                        let choose = choose.clone();
                        pack_image_tile(
                            &store,
                            &format!("{key}:{}:{}", pack.pack_id, image.shortcode),
                            image,
                            cell,
                            move || choose(&chosen),
                        )
                    })
                    .collect();
                Column(
                    Modifier::new()
                        .fill_max_width()
                        .grid(count, spacing, spacing),
                )
                .with_children(tiles)
            }
        },
        LazyColumnConfig {
            state,
            content_padding: padding,
            spacing,
            modifier: Modifier::new()
                .fill_max_width()
                .height(Dp(height.min(400.0)))
                .flex_shrink(1.0)
                .on_size_changed(move |size| {
                    columns.set_neq((((size.x - margin + gap) / (minimum + gap)) as usize).max(1));
                }),
            ..Default::default()
        },
    )
}

pub fn pack_image_tile(
    store: &Store,
    key: &str,
    image: &ImagePackImageEntry,
    cell: Dp,
    click: impl Fn() + 'static,
) -> View {
    let interactions = remember_with_key(
        format!("{key}:interaction"),
        repose_core::MutableInteractionSource::new,
    );
    let mime = image
        .mime
        .as_deref()
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let tgs = matches!(
        mime.as_str(),
        "application/x-tgsticker" | "application/tgs" | "image/tgs"
    ) || image
        .mxc_url
        .split(['?', '#'])
        .next()
        .is_some_and(|s| s.to_ascii_lowercase().ends_with(".tgs"));
    let original = tgs || matches!(mime.as_str(), "image/gif" | "image/webp" | "image/apng");
    let animated = original || image.is_animated == Some(true);
    let mut handle = None;
    if animated {
        let source = interactions.source();
        let active = source.collect_is_pressed()
            || source.collect_is_hovered()
            || source.collect_is_focused();
        let previous = remember_with_key(format!("{key}:active"), || Cell::new(false));
        let play = remember_with_key(format!("{key}:play"), || signal(false));
        let timer = remember_with_key(format!("{key}:delay"), || {
            repose_core::timer::Debouncer::new(Duration::from_millis(120))
        });
        if previous.replace(active) != active {
            if active {
                let play = play.clone();
                timer.call(move || play.set(true));
            } else {
                timer.cancel_pending();
                play.set_neq(false);
            }
        }
        if play.get() && !store.settings.get().reduce_motion {
            handle = store.animated_image_handle(&Store::file_image_key(&image.mxc_url, 128));
            if handle.is_none() {
                store.request_image_file(&image.mxc_url, 128);
            }
        }
    }
    if handle.is_none() {
        let source = if original {
            image.mxc_url.as_str()
        } else {
            image.thumbnail_mxc_uri.as_deref().unwrap_or(&image.mxc_url)
        };
        let key = if original {
            Store::file_image_key(source, 128)
        } else {
            format!("{source}@128")
        };
        handle = store.image_handle(&key);
        if handle.is_none() {
            if original {
                store.request_image_file(source, 128);
            } else {
                store.request_image(source, 128);
            }
        }
    }
    Center(Modifier::new().fill_max_width().height(cell)).child(
        Box(Modifier::new()
            .size(cell, cell)
            .clip_rounded(Dp(8.0))
            .background(theme().surface_variant)
            .semantics(
                Semantics::new(Role::Button).with_label(
                    image
                        .body
                        .clone()
                        .unwrap_or_else(|| image.shortcode.clone()),
                ),
            )
            .clickable_with_source(&interactions)
            .on_click(click))
        .child(match handle {
            Some(handle) => Image(Modifier::new().fill_max_size(), handle)
                .image_fit(repose_core::ImageFit::Contain),
            None => Box(Modifier::new()),
        }),
    )
}
