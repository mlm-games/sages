use std::rc::Rc;

use repose_core::PaddingValues;
use repose_core::prelude::*;
use repose_material::material3::*;
use repose_material::{Icon, Symbol};
use repose_ui::scroll::{ScrollArea, remember_scroll_state};
use repose_ui::*;

use crate::components::core::{icon_button, pad_hv};
use crate::l10n;
use crate::store::Store;
use crate::symbols::Symbols;

const SCREEN_CONTENT_RADIUS: Dp = Dp(16.0);

pub fn screen_app_bar_colors() -> TopAppBarColors {
    TopAppBarColors {
        container_color: Color::TRANSPARENT,
        scrolled_container_color: Color::TRANSPARENT,
        ..Default::default()
    }
}

pub fn toolbar(store: &Rc<Store>, title: String, actions: Vec<View>) -> View {
    toolbar_with_colors(store, title, actions, TopAppBarColors::default())
}

pub fn toolbar_with_colors(
    store: &Rc<Store>,
    title: String,
    actions: Vec<View>,
    colors: TopAppBarColors,
) -> View {
    let back = store.clone();
    TopAppBar(
        Text(title)
            .type_style(theme().typography.title_large)
            .font_weight(repose_core::FontWeight::SEMI_BOLD)
            .font_family(crate::theme::FONT_GOOGLE_SANS_FLEX)
            .max_lines(1)
            .overflow_ellipsize(),
        None,
        Some(
            icon_button(Symbols::arrow_back, move || back.pop_route())
                .semantics(Semantics::new(Role::Button).with_label(crate::l10n::text("back"))),
        ),
        actions,
        TopAppBarConfig {
            colors,
            ..Default::default()
        },
    )
}

pub fn screen_content(padding: PaddingValues, round_bottom: bool, body: View) -> View {
    let bottom = if round_bottom {
        SCREEN_CONTENT_RADIUS
    } else {
        Dp::ZERO
    };
    Box(Modifier::new().fill_max_size().padding_values(padding)).child(
        Box(Modifier::new()
            .fill_max_size()
            .clip_rounded_radii([SCREEN_CONTENT_RADIUS, SCREEN_CONTENT_RADIUS, bottom, bottom])
            .background(theme().colors.background))
        .child(body),
    )
}

pub fn screen_page(bar: View, body: View, bottom: Option<View>) -> View {
    Scaffold(
        move |padding| screen_content(padding, false, body.clone()),
        ScaffoldConfig {
            top_bar: Some(bar),
            bottom_bar: bottom,
            container_color: theme().surface_container,
            content_color: theme().on_surface,
            ..Default::default()
        },
    )
}

pub fn screen_progress(visible: bool, key: &str) -> View {
    use repose_ui::anim_ext::{AnimatedVisibilityConfig, AnimatedVisibilityLazy};

    AnimatedVisibilityLazy(
        visible,
        || {
            Box(Modifier::new()
                .fill_max_width()
                .padding_values(pad_hv(SCREEN_CONTENT_RADIUS, Dp::ZERO)))
            .child(WavyProgressIndicator(
                None,
                WavyProgressIndicatorConfig {
                    modifier: Modifier::new().fill_max_width(),
                    ..Default::default()
                },
            ))
        },
        AnimatedVisibilityConfig::with_key(key),
    )
}

pub fn page(bar: View, body: View, bottom: Option<View>) -> View {
    Scaffold(
        move |padding| {
            Box(Modifier::new().fill_max_size().padding_values(padding)).child(body.clone())
        },
        ScaffoldConfig {
            top_bar: Some(bar),
            bottom_bar: bottom,
            ..Default::default()
        },
    )
}

pub fn scrolling(key: &str, content: View) -> View {
    ScrollArea(
        Modifier::new().fill_max_size(),
        remember_scroll_state(key),
        content,
    )
}

pub fn rows(children: Vec<View>) -> View {
    Column(Modifier::new().fill_max_width()).with_children(children)
}

pub fn settings_section(title: String, rows: Vec<View>) -> View {
    Column(Modifier::new().fill_max_width().gap(Dp(4.0))).child((
        Text(title)
            .type_style(theme().typography.title_small)
            .color(theme().primary)
            .modifier(Modifier::new().padding_values(pad_hv(Dp(16.0), Dp(8.0)))),
        ElevatedCard(
            CardConfig {
                modifier: Modifier::new().fill_max_width(),
                shape_radius: Dp(16.0),
                ..Default::default()
            },
            move || Column(Modifier::new().fill_max_width()).with_children(rows),
        ),
    ))
}

pub fn platform_name() -> &'static str {
    if cfg!(target_family = "wasm") {
        return "WEB";
    }
    match std::env::consts::OS {
        "android" => "ANDROID",
        "ios" => "IOS",
        _ => "DESKTOP",
    }
}

pub fn section(key: &str) -> View {
    Text(l10n::text(key))
        .type_style(theme().typography.title_small)
        .font_weight(repose_core::FontWeight::SEMI_BOLD)
        .color(theme().primary)
        .modifier(
            Modifier::new()
                .padding_values(pad_hv(Dp(16.0), Dp(8.0)))
                .align_self(AlignSelf::START),
        )
}

pub fn action_row(
    title: String,
    detail: Option<String>,
    icon: Symbol,
    click: impl Fn() + 'static,
) -> View {
    ListItem(
        title,
        detail,
        None,
        Some(Icon(icon).size(Sp(24.0)).color(theme().on_surface_variant)),
        None,
        Some(Rc::new(click)),
        None,
        ListItemConfig {
            horizontal_padding: Dp(12.0),
            trailing_padding: Dp(12.0),
            ..Default::default()
        },
    )
}

pub fn action_row_with_title(
    title: String,
    detail: Option<String>,
    supporting: Option<String>,
    leading: View,
    click: impl Fn() + 'static,
) -> View {
    ListItem(
        title,
        supporting,
        detail,
        Some(leading),
        Some(
            Icon(Symbols::keyboard_arrow_right)
                .size(Sp(24.0))
                .color(theme().on_surface_variant),
        ),
        Some(Rc::new(click)),
        None,
        ListItemConfig {
            horizontal_padding: Dp(12.0),
            trailing_padding: Dp(12.0),
            ..Default::default()
        },
    )
}

pub fn field(key: &str, value: &Rc<Signal<String>>) -> View {
    let state = value.clone();
    OutlinedTextField(
        Modifier::new().fill_max_width(),
        state.get(),
        move |s| state.set(s),
        OutlinedTextFieldConfig {
            label: Some(l10n::text(key)),
            single_line: true,
            ..Default::default()
        },
    )
}

pub fn button(text: String, enabled: bool, click: impl Fn() + 'static) -> View {
    Button(
        Modifier::new(),
        click,
        ButtonConfig {
            enabled,
            ..Default::default()
        },
        move || Text(text),
    )
}

pub fn button_with_icon(
    text: String,
    icon: Symbol,
    enabled: bool,
    click: impl Fn() + 'static,
) -> View {
    Button(
        Modifier::new(),
        click,
        ButtonConfig {
            enabled,
            content_padding: Some(ButtonDefaults::ICON_CONTENT_PADDING),
            ..Default::default()
        },
        move || {
            Row(Modifier::new()
                .gap(ButtonDefaults::ICON_SPACING)
                .align_items(AlignItems::CENTER))
            .child((Icon(icon).size(Sp(18.0)), Text(text).single_line()))
        },
    )
}

pub fn tabs(
    index: usize,
    items: Vec<(String, Option<Symbol>)>,
    select: impl Fn(usize) + 'static,
) -> View {
    tab_row(index, items, select, TabRowConfig::default(), PrimaryTabRow)
}

pub fn surface_tabs(
    index: usize,
    items: Vec<(String, Option<Symbol>)>,
    select: impl Fn(usize) + 'static,
    row: fn(usize, Vec<Tab>, TabRowConfig) -> View,
) -> View {
    surface_tabs_with(index, items, select, row, TabRowConfig::default())
}

pub fn surface_tabs_with(
    index: usize,
    items: Vec<(String, Option<Symbol>)>,
    select: impl Fn(usize) + 'static,
    row: fn(usize, Vec<Tab>, TabRowConfig) -> View,
    config: TabRowConfig,
) -> View {
    tab_row(
        index,
        items,
        select,
        TabRowConfig {
            container_color: Color::TRANSPARENT,
            ..config
        },
        row,
    )
}

fn tab_row(
    index: usize,
    items: Vec<(String, Option<Symbol>)>,
    select: impl Fn(usize) + 'static,
    config: TabRowConfig,
    row: fn(usize, Vec<Tab>, TabRowConfig) -> View,
) -> View {
    let has_icons = items.iter().any(|(_, icon)| icon.is_some());
    let select = Rc::new(select);
    row(
        index,
        items
            .into_iter()
            .enumerate()
            .map(|(i, (label, icon))| {
                let select = select.clone();
                Tab {
                    label,
                    icon: icon.map(|i| Icon(i).size(Sp(24.0))),
                    on_click: Rc::new(move || select(i)),
                    enabled: true,
                    interaction_source: None,
                    label_view: None,
                }
            })
            .collect(),
        TabRowConfig {
            height: Dp(if has_icons { 72.0 } else { 48.0 }),
            ..config
        },
    )
}

pub fn loading() -> View {
    Center(Modifier::new().fill_max_size()).child(LoadingIndicator(None, Default::default()))
}

pub fn error(message: String, retry: impl Fn() + 'static) -> View {
    crate::components::core::empty_state(
        Icon(Symbols::error).size(Sp(48.0)),
        message,
        None,
        Some(button(l10n::text("retry"), true, retry)),
    )
}

pub fn form(state: Rc<DialogState>, title: String, body: View, confirm: View) -> View {
    form_with_icon(state, title, body, confirm, None)
}

pub fn form_with_icon(
    state: Rc<DialogState>,
    title: String,
    body: View,
    confirm: View,
    icon: Option<Symbol>,
) -> View {
    let cancel = state.clone();
    AlertDialog(
        state,
        Text(title),
        body,
        confirm,
        Some(TextButton(
            Modifier::new(),
            move || cancel.dismiss(),
            ButtonConfig::default(),
            || Text(l10n::text("cancel")),
        )),
        AlertDialogConfig {
            modifier: Modifier::new().fill_max_width(),
            max_width: Dp(560.0),
            icon: icon.map(|s| Icon(s).size(Sp(24.0)).color(theme().on_surface_variant)),
            ..Default::default()
        },
    )
}

pub fn stacked(body: View, overlay: View) -> View {
    ZStack(Modifier::new().fill_max_size()).child((body, overlay))
}
