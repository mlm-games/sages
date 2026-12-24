use std::{io::Read, path::Path, rc::Rc, sync::Arc};

use repose_core::{FontWeight, PaddingValues, prelude::*};
use repose_material::{Icon, Symbol, material3::*};
use repose_ui::*;
use sages_core::{
    CoreClient, FfiError, ImagePackImageEntry, ImagePackSummary, PackImageDraft, PackWrite,
};

use super::layout::{error, loading, page, scrolling, stacked};
use crate::{app::show_snackbar, l10n, request::Request, store::Store, symbols::Symbols};

#[derive(Clone)]
struct PendingImage {
    id: uuid::Uuid,
    bytes: Arc<[u8]>,
    shortcode: String,
    error: Option<&'static str>,
    mime: String,
}

fn shortcode_error(
    stored: &[ImagePackImageEntry],
    pending: &[PendingImage],
    self_index: usize,
    value: &str,
) -> Option<&'static str> {
    if value.is_empty() {
        Some("enter_a_shortcode")
    } else if !value
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        Some("use_letters_numbers_and_only")
    } else if value.encode_utf16().count() > 100 {
        Some("shortcodes_can_be_at_most_100_characters")
    } else if stored.iter().any(|image| image.shortcode == value)
        || pending
            .iter()
            .enumerate()
            .any(|(index, image)| index != self_index && image.shortcode == value)
    {
        Some("this_shortcode_is_already_used")
    } else {
        None
    }
}

#[derive(Clone, Default)]
struct Pack {
    key: Option<String>,
    name: String,
    usage: Vec<String>,
    global: bool,
    stored: Vec<ImagePackImageEntry>,
    pending: Vec<PendingImage>,
    dirty: bool,
}

impl From<&ImagePackSummary> for Pack {
    fn from(pack: &ImagePackSummary) -> Self {
        Self {
            key: Some(pack.state_key.clone()),
            name: pack.display_name.clone().unwrap_or_default(),
            usage: pack.usage.clone(),
            global: pack.is_global,
            stored: pack.images.clone(),
            ..Self::default()
        }
    }
}

enum Mutation {
    Cancelled,
    Save,
    Remove(usize),
    Global(usize, bool),
    Import(usize, Vec<ImageInput>),
    Noop,
}

pub fn image_pack_editor_screen(store: Rc<Store>, room_id: String) -> View {
    let load = remember_with_key(
        format!("packs:load:{room_id}"),
        Request::<(bool, Vec<ImagePackSummary>)>::new,
    );
    let work = remember_with_key(
        format!("packs:work:{room_id}"),
        Request::<(Mutation, Vec<String>)>::new,
    );
    let packs = remember_with_key(format!("packs:drafts:{room_id}"), || {
        signal(Vec::<Pack>::new())
    });
    let loaded = remember_with_key(format!("packs:loaded:{room_id}"), || signal(None::<bool>));
    let discard = remember_with_key(format!("packs:discard:{room_id}"), DialogState::new);
    let saving_packs = remember_with_key(format!("packs:saving:{room_id}"), || {
        signal(std::collections::HashSet::<usize>::new())
    });
    let uploading = remember_with_key(format!("packs:uploading:{room_id}"), || {
        signal(None::<(Arc<std::sync::atomic::AtomicUsize>, usize)>)
    });
    if loaded.get().is_none() && load.value().is_none() && !load.pending() {
        load_packs(&load, &store, &room_id);
    }
    if let Some(Ok(data)) = load.value().filter(|_| loaded.get().is_none()) {
        packs.set(data.1.iter().map(Pack::from).collect());
        loaded.set(Some(data.0));
    }
    if let Some(result) = work.take() {
        match result {
            Ok(result) => {
                let errors = result.1.clone();
                match &result.0 {
                    Mutation::Cancelled => {}
                    Mutation::Save => {
                        saving_packs.set(std::collections::HashSet::new());
                        uploading.set(None);
                        if errors.is_empty() {
                            show_snackbar(l10n::text("image_packs_saved"));
                        }
                        loaded.set(None);
                        load_packs(&load, &store, &room_id);
                    }
                    Mutation::Remove(index) => {
                        packs.update(|packs| {
                            packs.remove(*index);
                        });
                        saving_packs.update(|set| {
                            set.remove(index);
                        });
                    }
                    Mutation::Global(index, enabled) => {
                        packs.update(|packs| {
                            packs[*index].global = *enabled;
                        });
                        saving_packs.update(|set| {
                            set.remove(index);
                        });
                        if errors.is_empty() {
                            show_snackbar(l10n::text("updated"));
                        }
                    }
                    Mutation::Import(index, images) => {
                        packs.update(|packs| add_images(&mut packs[*index], images));
                        if packs
                            .get()
                            .get(*index)
                            .is_some_and(|pack| pack.key.is_none())
                        {
                            show_snackbar(l10n::text("give_this_pack_a_name_then_save"));
                        }
                    }
                    Mutation::Noop => {
                        saving_packs.set(std::collections::HashSet::new());
                    }
                }
                if !errors.is_empty() {
                    show_snackbar(errors.join("\n"));
                }
                if !matches!(
                    result.0,
                    Mutation::Import(..) | Mutation::Cancelled | Mutation::Noop
                ) {
                    store.invalidate_image_packs();
                }
            }
            Err(message) => {
                saving_packs.set(std::collections::HashSet::new());
                uploading.set(None);
                show_snackbar(message);
            }
        }
    }

    let drafts = packs.get();
    let saving = work.pending();
    let editable = loaded.get() == Some(true) && !saving;
    let dirty = drafts.iter().any(|pack| pack.dirty);
    let close = {
        let store = store.clone();
        let discard = discard.clone();
        move || {
            if dirty {
                discard.show();
            } else {
                store.pop_route();
            }
        }
    };
    let save = {
        let store = store.clone();
        let room = room_id.clone();
        let work = work.clone();
        let packs = packs.clone();
        let saving_packs = saving_packs.clone();
        let uploading = uploading.clone();
        move || {
            let drafts = packs.get();
            let targets: Vec<(usize, Pack)> = drafts
                .into_iter()
                .enumerate()
                .filter(|(_, pack)| {
                    pack.dirty && (!pack.stored.is_empty() || !pack.pending.is_empty())
                })
                .collect();
            if targets.is_empty() {
                show_snackbar(l10n::text("add_at_least_one_image_before_saving"));
                return;
            }
            saving_packs.set(targets.iter().map(|(index, _)| *index).collect());
            let total = targets.iter().map(|(_, pack)| pack.pending.len() + 1).sum();
            let completed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            uploading.set(Some((completed.clone(), total)));
            let room = room.clone();
            work.start(&store, move |client| async move {
                let mut failures: Vec<String> = Vec::new();
                let advance = || {
                    completed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    crate::platform::wake_event_loop();
                };
                for (_, pack) in targets {
                    let mut images: Vec<PackImageDraft> = pack
                        .stored
                        .iter()
                        .map(|image| PackImageDraft {
                            shortcode: image.shortcode.clone(),
                            mxc_url: image.mxc_url.clone(),
                            body: image.body.clone(),
                            info_json: image.info_json.clone(),
                        })
                        .collect();
                    for pending in &pack.pending {
                        let fallback = if pending.shortcode.is_empty() {
                            l10n::text("an_image")
                        } else {
                            pending.shortcode.clone()
                        };
                        if pending.error.is_some() {
                            failures.push(fallback);
                            advance();
                            continue;
                        }
                        match client
                            .upload_pack_image(pending.bytes.to_vec(), pending.mime.clone())
                            .await
                        {
                            Ok(uploaded) => images.push(PackImageDraft {
                                shortcode: pending.shortcode.clone(),
                                mxc_url: uploaded.mxc_url,
                                body: None,
                                info_json: Some(uploaded.info_json),
                            }),
                            Err(_) => failures.push(fallback),
                        }
                        advance();
                    }
                    if pack.name.trim().is_empty() {
                        failures.push(l10n::text("an_unnamed_pack"));
                    } else if write_pack(&client, &room, &pack, images).await.is_err() {
                        failures.push(pack.name.clone());
                    }
                    advance();
                }
                let errors = if failures.is_empty() {
                    Vec::new()
                } else {
                    vec![l10n::text_with(
                        "could_not_save_images",
                        &[&failures.join(", ")],
                    )]
                };
                Ok((Mutation::Save, errors))
            });
        }
    };
    let bar = TopAppBar(
        Text(l10n::text("sticker_pack_new_pack"))
            .type_style(theme().typography.title_large)
            .font_weight(FontWeight::BOLD),
        None,
        Some(pack_button(Symbols::close, !saving, close, None)),
        vec![pack_button(
            Symbols::save,
            editable && dirty && !saving,
            save,
            Some("sticker_pack_save"),
        )],
        TopAppBarConfig::default(),
    );
    let grid = match loaded.get() {
        Some(_) => pack_grid(
            &store,
            &room_id,
            &packs,
            &work,
            &drafts,
            editable,
            &saving_packs,
        ),
        None => match load.value() {
            Some(Err(message)) => {
                let store = store.clone();
                let room = room_id.clone();
                error(message, move || load_packs(&load, &store, &room))
            }
            _ => loading(),
        },
    };
    let mut body = vec![notice("sticker_pack_unencrypted_notice")];
    if loaded.get() == Some(false) {
        body.push(notice("sticker_pack_editing_disabled"));
    }
    if let Some((completed, total)) = uploading.get() {
        body.push(
            Box(Modifier::new().fill_max_width()).child(WavyProgressIndicator(
                Some(completed.load(std::sync::atomic::Ordering::Relaxed) as f32 / total as f32),
                WavyProgressIndicatorConfig {
                    modifier: Modifier::new().fill_max_width(),
                    ..Default::default()
                },
            )),
        );
    }
    body.push(Box(Modifier::new().fill_max_width().weight(1.0)).child(grid));
    body.push(
        Box(Modifier::new().fill_max_width().padding(Dp(16.0))).child(OutlinedButton(
            Modifier::new().fill_max_width(),
            move || {
                packs.update(|packs| {
                    packs.push(Pack {
                        dirty: true,
                        ..Default::default()
                    })
                });
            },
            ButtonConfig {
                enabled: editable,
                ..Default::default()
            },
            || {
                Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                    Icon(Symbols::add).size(Sp(18.0)),
                    Text(l10n::text("sticker_pack_create")),
                ))
            },
        )),
    );
    let frame = page(
        bar,
        Column(Modifier::new().fill_max_size()).with_children(body),
        None,
    );
    let discard_dismiss = discard.clone();
    let confirm = Button(
        Modifier::new(),
        move || store.pop_route(),
        ButtonConfig {
            container_color: Some(theme().error),
            ..Default::default()
        },
        || Text(l10n::text("sticker_pack_discard_confirm")),
    );
    stacked(
        frame,
        AlertDialog(
            discard,
            Text(l10n::text("sticker_pack_discard_title")),
            Text(l10n::text("sticker_pack_discard_message")),
            confirm,
            Some(TextButton(
                Modifier::new(),
                move || discard_dismiss.dismiss(),
                ButtonConfig::default(),
                || Text(l10n::text("sticker_pack_discard_cancel")),
            )),
            AlertDialogConfig {
                modifier: Modifier::new().fill_max_width(),
                max_width: Dp(560.0),
                ..Default::default()
            },
        ),
    )
}

fn load_packs(request: &Request<(bool, Vec<ImagePackSummary>)>, store: &Store, room: &str) {
    let room = room.to_owned();
    request.start(store, move |client| async move {
        let editable = client.can_edit_image_packs(room.clone()).await?;
        let mut packs = client.list_image_packs(room.clone()).await?;
        packs.retain(|pack| pack.source_room == room);
        Ok((editable, packs))
    });
}

async fn write_pack(
    client: &CoreClient,
    room: &str,
    pack: &Pack,
    images: Vec<PackImageDraft>,
) -> Result<String, FfiError> {
    let write = PackWrite {
        state_key: String::new(),
        display_name: pack.name.trim().to_owned(),
        usage: pack.usage.clone(),
        images,
    };
    client
        .write_room_image_pack(room.to_owned(), pack.key.clone(), write)
        .await
}

fn pack_grid(
    store: &Rc<Store>,
    room: &str,
    packs: &Rc<Signal<Vec<Pack>>>,
    work: &Rc<Request<(Mutation, Vec<String>)>>,
    drafts: &[Pack],
    can_edit: bool,
    saving_packs: &Rc<Signal<std::collections::HashSet<usize>>>,
) -> View {
    let saving_set = saving_packs.get();
    let mut sections = Vec::new();
    if drafts.is_empty() {
        sections.push(
            Center(Modifier::new().fill_max_width().height(Dp(200.0)))
                .child(Text(l10n::text("sticker_pack_no_packs")).color(theme().on_surface_variant)),
        );
    }
    for (index, draft) in drafts.iter().enumerate() {
        let pack_saving = saving_set.contains(&index);
        let editable = can_edit && !pack_saving;
        let name = OutlinedTextField(
            Modifier::new().weight(1.0),
            draft.name.clone(),
            {
                let packs = packs.clone();
                move |value| edit(&packs, index, |pack| pack.name = value)
            },
            OutlinedTextFieldConfig {
                label: Some(l10n::text("sticker_pack_display_name")),
                enabled: editable,
                ..Default::default()
            },
        );
        let add = pack_button(
            Symbols::add_photo_alternate,
            editable,
            {
                let (store, work) = (store.clone(), work.clone());
                move || {
                    #[cfg(target_family = "wasm")]
                    pick_web_images(&work, index, false);
                    #[cfg(not(target_family = "wasm"))]
                    {
                        let (store, work) = (store.clone(), work.clone());
                        crate::platform::pick_files(
                            "Images".into(),
                            &["png", "jpg", "jpeg", "webp", "gif", "tgs", "apng", "avif"],
                            true,
                            move |paths| {
                                import_images(&store, &work, index, move || read_images(paths))
                            },
                        );
                    }
                }
            },
            Some("sticker_pack_add_images"),
        );
        let zip = pack_button(
            Symbols::folder_zip,
            editable,
            {
                let (store, work) = (store.clone(), work.clone());
                move || {
                    #[cfg(target_family = "wasm")]
                    pick_web_images(&work, index, true);
                    #[cfg(not(target_family = "wasm"))]
                    {
                        let (store, work) = (store.clone(), work.clone());
                        crate::platform::pick_file("ZIP".into(), &["zip"], move |path| {
                            import_images(&store, &work, index, move || {
                                let file = std::fs::File::open(path).map_err(|_| {
                                    FfiError::Msg(l10n::text("sticker_pack_zip_unreadable"))
                                })?;
                                read_zip(file)
                            });
                        });
                    }
                }
            },
            Some("sticker_pack_import_zip"),
        );
        let remove = pack_button(
            Symbols::delete,
            editable,
            {
                let (packs, store, work) = (packs.clone(), store.clone(), work.clone());
                let saving_packs = saving_packs.clone();
                let room = room.to_owned();
                let key = draft.key.clone();
                move || match &key {
                    Some(key) => {
                        saving_packs.update(|set| {
                            set.insert(index);
                        });
                        let (room, key) = (room.clone(), key.clone());
                        work.start(&store, move |client| async move {
                            match client.remove_image_pack(room, key).await {
                                Ok(()) => Ok((Mutation::Remove(index), Vec::new())),
                                Err(_) => Ok((
                                    Mutation::Noop,
                                    vec![l10n::text("could_not_remove_this_pack")],
                                )),
                            }
                        });
                    }
                    None => packs.update(|packs| {
                        packs.remove(index);
                    }),
                }
            },
            Some("sticker_pack_remove"),
        );
        let usages: [(&str, &[&str]); 3] = [
            ("sticker_pack_usage_any", &[]),
            ("sticker_pack_emoticon", &["emoticon"]),
            ("sticker_pack_sticker", &["sticker"]),
        ];
        let selected = usages
            .iter()
            .position(|(_, usage)| !usage.is_empty() && draft.usage == *usage)
            .unwrap_or_default();
        let segments = usages
            .iter()
            .enumerate()
            .map(|(segment, (label, usage))| {
                let packs = packs.clone();
                let usage: Vec<_> = usage.iter().map(|value| (*value).to_owned()).collect();
                SegmentConfig {
                    label: l10n::text(label),
                    icon: (selected == segment).then(|| Icon(Symbols::check).size(Sp(16.0))),
                    on_click: Rc::new(move || {
                        edit(&packs, index, |pack| pack.usage = usage.clone())
                    }),
                    enabled: editable,
                    ..Default::default()
                }
            })
            .collect();
        let usage = Row(Modifier::new()
            .fill_max_width()
            .gap(Dp(8.0))
            .align_items(AlignItems::CENTER))
        .child((
            Box(Modifier::new().weight(1.0)).child(Text(l10n::text("sticker_pack_usage"))),
            SegmentedButton(&[selected], segments, SegmentedButtonConfig::default()),
        ));
        let global = Switch(
            draft.global,
            {
                let (packs, store, work) = (packs.clone(), store.clone(), work.clone());
                let saving_packs = saving_packs.clone();
                let room = room.to_owned();
                let key = draft.key.clone();
                move |enabled| {
                    if let Some(key) = key.clone() {
                        packs.update(|packs| {
                            packs[index].global = enabled;
                        });
                        saving_packs.update(|set| {
                            set.insert(index);
                        });
                        let room = room.clone();
                        work.start(&store, move |client| async move {
                            match client.set_image_pack_enabled(room, key, enabled).await {
                                Ok(()) => Ok((Mutation::Global(index, enabled), Vec::new())),
                                Err(_) => Ok((
                                    Mutation::Global(index, !enabled),
                                    vec![l10n::text("could_not_update_this_pack")],
                                )),
                            }
                        });
                    }
                }
            },
            SwitchConfig {
                enabled: editable && draft.key.is_some(),
                ..Default::default()
            },
        );
        let global = Row(Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER))
        .child((
            Box(Modifier::new().weight(1.0))
                .child(Text(l10n::text("sticker_pack_enable_globally"))),
            global,
        ));
        let mut tiles = Vec::new();
        for (image_index, image) in draft.stored.iter().enumerate() {
            let mxc = image.thumbnail_mxc_uri.as_deref().unwrap_or(&image.mxc_url);
            store.request_image(mxc, 128);
            let preview = store
                .image_handle(&format!("{mxc}@128"))
                .map(|handle| {
                    Image(Modifier::new().fill_max_size(), handle)
                        .image_fit(repose_core::ImageFit::Contain)
                })
                .unwrap_or_else(|| {
                    Icon(Symbols::image)
                        .size(Sp(24.0))
                        .color(theme().on_surface_variant)
                });
            let packs = packs.clone();
            tiles.push(tile(
                preview,
                Text(image.shortcode.clone())
                    .type_style(theme().typography.label_medium)
                    .color(theme().on_surface_variant)
                    .max_lines(1)
                    .overflow_ellipsize()
                    .modifier(Modifier::new().padding(Dp(4.0))),
                editable,
                move || {
                    edit(&packs, index, |pack| {
                        pack.stored.remove(image_index);
                    });
                },
            ));
        }
        for (image_index, image) in draft.pending.iter().enumerate() {
            let preview = remember_with_key(format!("packs:preview:{}", image.id), || {
                if image.mime == "application/x-tgsticker" {
                    None
                } else {
                    store.create_image_preview(&image.bytes)
                }
            });
            let image_view = preview
                .as_ref()
                .as_ref()
                .map(|preview| {
                    Image(Modifier::new().fill_max_size(), preview.handle)
                        .image_fit(repose_core::ImageFit::Contain)
                })
                .unwrap_or_else(|| Icon(Symbols::image).size(Sp(24.0)));
            let shortcode = OutlinedTextField(
                Modifier::new().fill_max_width().height(Dp(80.0)),
                image.shortcode.clone(),
                {
                    let packs = packs.clone();
                    move |value| {
                        edit(&packs, index, |pack| {
                            let error =
                                shortcode_error(&pack.stored, &pack.pending, image_index, &value);
                            pack.pending[image_index].shortcode = value;
                            pack.pending[image_index].error = error;
                        })
                    }
                },
                OutlinedTextFieldConfig {
                    placeholder: Some(l10n::text("sticker_pack_shortcode")),
                    single_line: true,
                    keyboard_options: repose_core::KeyboardOptions {
                        ime_action: repose_core::ImeAction::Done,
                        ..repose_core::KeyboardOptions::DEFAULT
                    },
                    is_error: image.error.is_some(),
                    supporting_text: Some(image.error.map(l10n::text).unwrap_or_default()),
                    enabled: editable,
                    ..Default::default()
                },
            );
            let packs = packs.clone();
            tiles.push(tile(image_view, shortcode, editable, move || {
                edit(&packs, index, |pack| {
                    pack.pending.remove(image_index);
                });
            }));
        }
        let mut header_children: Vec<View> = vec![name];
        if pack_saving {
            header_children.push(
                Box(Modifier::new().padding_values(PaddingValues {
                    left: Dp(8.0),
                    ..PaddingValues::default()
                }))
                .child(CircularWavyProgressIndicator(
                    None,
                    CircularWavyProgressIndicatorConfig {
                        size: Dp(20.0),
                        ..Default::default()
                    },
                )),
            );
        } else {
            header_children.push(add);
            header_children.push(zip);
            header_children.push(remove);
        }
        sections.push(
            Column(Modifier::new().fill_max_width().gap(Dp(8.0))).child((
                Row(Modifier::new()
                    .fill_max_width()
                    .align_items(AlignItems::CENTER))
                .with_children(header_children),
                usage,
                global,
                FlowRow(Modifier::new().fill_max_width(), Default::default()).with_children(tiles),
            )),
        );
    }
    scrolling(
        &format!("packs:grid:{room}"),
        Column(
            Modifier::new()
                .fill_max_width()
                .padding(Dp(16.0))
                .gap(Dp(16.0)),
        )
        .with_children(sections),
    )
}

fn edit(packs: &Signal<Vec<Pack>>, index: usize, change: impl FnOnce(&mut Pack)) {
    packs.update(|drafts| {
        let pack = &mut drafts[index];
        change(pack);
        pack.dirty = true;
    });
}

#[derive(Clone)]
struct ImageInput {
    base: String,
    mime: &'static str,
    bytes: Arc<[u8]>,
}

const MAX_IMPORT_IMAGES: usize = 500;
const MAX_IMAGE_BYTES: u64 = 25 * 1024 * 1024;
const MAX_IMPORT_BYTES: u64 = 250 * 1024 * 1024;

fn image_name(path: &Path) -> Option<(String, &'static str)> {
    let mime = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "apng" => "image/apng",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "tgs" => "application/x-tgsticker",
        _ => return None,
    };
    Some((path.file_stem()?.to_string_lossy().into_owned(), mime))
}

#[cfg(target_family = "wasm")]
fn pick_web_images(work: &Request<(Mutation, Vec<String>)>, index: usize, zip: bool) {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;

    if work.pending() {
        return;
    }
    let Some(input) = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.create_element("input").ok())
        .and_then(|element| element.dyn_into::<web_sys::HtmlInputElement>().ok())
    else {
        show_snackbar(l10n::text("sticker_pack_zip_failed"));
        return;
    };
    input.set_type("file");
    input.set_multiple(!zip);
    input.set_accept(if zip {
        ".zip"
    } else {
        ".png,.jpg,.jpeg,.webp,.gif,.tgs,.apng,.avif"
    });
    let selection = js_sys::Promise::new(&mut |resolve, _| {
        input.set_onchange(Some(&resolve));
        input.set_oncancel(Some(&resolve));
    });
    input.click();
    work.start_local(async move {
        let failed = |_| FfiError::Msg(l10n::text("sticker_pack_zip_failed"));
        JsFuture::from(selection).await.map_err(failed)?;
        let Some(files) = input.files().filter(|files| files.length() != 0) else {
            return Ok((Mutation::Cancelled, Vec::new()));
        };
        let mut images = Vec::new();
        let mut remaining = MAX_IMPORT_BYTES;
        for i in 0..files.length().min(MAX_IMPORT_IMAGES as u32) {
            let Some(file) = files.item(i) else { continue };
            let size = file.size() as u64;
            if size == 0 || size > remaining || (!zip && size > MAX_IMAGE_BYTES) {
                continue;
            }
            if zip {
                let buffer = JsFuture::from(file.array_buffer()).await.map_err(failed)?;
                images = read_zip(std::io::Cursor::new(
                    js_sys::Uint8Array::new(&buffer).to_vec(),
                ))?;
                break;
            }
            let Some((base, mime)) = image_name(Path::new(&file.name())) else {
                continue;
            };
            let buffer = JsFuture::from(file.array_buffer()).await.map_err(failed)?;
            let bytes = js_sys::Uint8Array::new(&buffer).to_vec().into();
            images.push(ImageInput { base, mime, bytes });
            remaining -= size;
        }
        if images.is_empty() {
            return Err(FfiError::Msg(l10n::text("sticker_pack_zip_failed")));
        }
        Ok((Mutation::Import(index, images), Vec::new()))
    });
}

#[cfg(not(target_family = "wasm"))]
fn read_images(paths: Vec<std::path::PathBuf>) -> Result<Vec<ImageInput>, FfiError> {
    let mut images = Vec::new();
    let mut remaining = MAX_IMPORT_BYTES;
    for path in paths.into_iter().take(MAX_IMPORT_IMAGES) {
        let Some((base, mime)) = image_name(&path) else {
            continue;
        };
        let file = std::fs::File::open(&path).map_err(|error| FfiError::Msg(error.to_string()))?;
        if let Some(bytes) = bounded_image(file, &mut remaining) {
            images.push(ImageInput { base, mime, bytes });
        }
    }
    Ok(images)
}

fn read_zip(file: impl Read + std::io::Seek) -> Result<Vec<ImageInput>, FfiError> {
    let error = || FfiError::Msg(l10n::text("sticker_pack_zip_unreadable"));
    let mut archive = zip::ZipArchive::new(file).map_err(|_| error())?;
    let mut images = Vec::new();
    let mut remaining = MAX_IMPORT_BYTES;
    for index in 0..archive.len() {
        if images.len() == MAX_IMPORT_IMAGES || remaining == 0 {
            break;
        }
        let Ok(entry) = archive.by_index(index) else {
            continue;
        };
        if !entry.is_file() || entry.size() > MAX_IMAGE_BYTES.min(remaining) {
            continue;
        }
        let name = entry.name().rsplit(['/', '\\']).next().unwrap_or_default();
        if name.starts_with('.') || name.to_ascii_lowercase().starts_with("thumbnail.") {
            continue;
        }
        let Some((base, mime)) = image_name(Path::new(name)) else {
            continue;
        };
        if let Some(bytes) = bounded_image(entry, &mut remaining) {
            images.push(ImageInput { base, mime, bytes });
        }
    }
    Ok(images)
}

fn bounded_image(reader: impl Read, remaining: &mut u64) -> Option<Arc<[u8]>> {
    let limit = MAX_IMAGE_BYTES.min(*remaining);
    let mut bytes = Vec::new();
    let count = reader.take(limit + 1).read_to_end(&mut bytes).ok()? as u64;
    if count == 0 || count > limit {
        return None;
    }
    *remaining -= count;
    Some(bytes.into())
}

#[cfg(not(target_family = "wasm"))]
fn import_images(
    store: &Store,
    work: &Request<(Mutation, Vec<String>)>,
    index: usize,
    read: impl FnOnce() -> Result<Vec<ImageInput>, FfiError> + Send + 'static,
) {
    if work.pending() {
        return;
    }
    work.start(store, move |_| async move {
        let images = tokio::task::spawn_blocking(read)
            .await
            .map_err(|error| FfiError::Msg(error.to_string()))??;
        if images.is_empty() {
            return Err(FfiError::Msg(l10n::text("sticker_pack_zip_failed")));
        }
        Ok((Mutation::Import(index, images), Vec::new()))
    });
}

fn add_images(pack: &mut Pack, images: &[ImageInput]) {
    let bases: Vec<_> = images.iter().map(|image| image.base.clone()).collect();
    let taken: Vec<_> = pack
        .stored
        .iter()
        .map(|image| image.shortcode.clone())
        .chain(pack.pending.iter().map(|image| image.shortcode.clone()))
        .collect();
    let codes = sages_core::suggest_image_shortcodes(&bases, &taken);
    pack.pending.extend(
        images
            .iter()
            .zip(codes)
            .map(|(image, shortcode)| PendingImage {
                id: uuid::Uuid::new_v4(),
                bytes: image.bytes.clone(),
                shortcode,
                error: None,
                mime: image.mime.to_owned(),
            }),
    );
    pack.dirty = true;
}

fn tile(preview: View, label: View, editable: bool, remove: impl Fn() + 'static) -> View {
    let image = Center(
        Modifier::new()
            .fill_max_width()
            .height(Dp(88.0))
            .clip_rounded(Dp(8.0))
            .background(theme().surface_container),
    )
    .child(preview);
    let image = if editable {
        ZStack(Modifier::new().fill_max_width().height(Dp(88.0))).child((
            image,
            Box(Modifier::new()
                .absolute()
                .inset(None, Some(Dp::ZERO), Some(Dp::ZERO), None)
                .size(Dp(48.0), Dp(48.0))
                .clip_rounded(Dp(24.0))
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER)
                .on_click(remove))
            .child(
                Box(Modifier::new()
                    .size(Dp(24.0), Dp(24.0))
                    .clip_rounded(Dp(12.0))
                    .background(theme().error_container)
                    .align_items(AlignItems::CENTER)
                    .justify_content(JustifyContent::CENTER))
                .child(
                    Icon(Symbols::close)
                        .size(Sp(14.0))
                        .color(theme().on_error_container)
                        .semantics(
                            Semantics::new(Role::Image)
                                .with_label(l10n::text("sticker_pack_remove")),
                        ),
                ),
            ),
        ))
    } else {
        image
    };
    Column(
        Modifier::new()
            .width(Dp(108.0))
            .padding(Dp(4.0))
            .gap(Dp(4.0)),
    )
    .child((
        image,
        Box(Modifier::new()
            .fill_max_width()
            .height(Dp(80.0))
            .align_items(AlignItems::CENTER))
        .child(label),
    ))
}

fn notice(key: &str) -> View {
    Text(l10n::text(key))
        .type_style(theme().typography.body_small)
        .color(theme().on_surface_variant)
        .modifier(
            Modifier::new().padding_values(crate::components::core::pad_hv(Dp(16.0), Dp(8.0))),
        )
}

fn pack_button(
    icon: Symbol,
    enabled: bool,
    click: impl Fn() + 'static,
    label: Option<&str>,
) -> View {
    let button = IconButton(
        Icon(icon).size(Sp(24.0)),
        click,
        IconButtonConfig {
            enabled,
            ..Default::default()
        },
    );
    match label {
        Some(label) => button.semantics(Semantics::new(Role::Button).with_label(l10n::text(label))),
        None => button,
    }
}
