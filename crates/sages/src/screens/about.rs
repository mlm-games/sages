use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use repose_core::prelude::*;
use repose_material::material3::{ListItem, ListItemConfig};
use repose_ui::*;

use crate::l10n;
use crate::screens::layout::{page, platform_name, scrolling, settings_section, toolbar};
use crate::store::{Route, Store};

const TAPS_TO_UNLOCK: i32 = 7;
const SOURCE_URL: &str = "https://github.com/mlm-games/sages";
const ISSUES_URL: &str = "https://github.com/mlm-games/sages/issues";

fn open_link(url: &str) {
    let _ = crate::platform::open_url(url);
}

pub fn about_screen(store: Rc<Store>) -> View {
    let bar = toolbar(&store, l10n::text("setting_about"), Vec::new());
    let version = env!("CARGO_PKG_VERSION").to_owned();
    let git_sha = option_env!("GIT_SHA").unwrap_or("unknown").to_owned();
    let build = format!(
        "{} · {}",
        platform_name(),
        git_sha.chars().take(7).collect::<String>()
    );
    let taps = remember_with_key("about:unlock-taps", || Rc::new(Cell::new(TAPS_TO_UNLOCK)));

    let unlock = {
        let (store, taps) = (store.clone(), taps.clone());
        Rc::new(move || {
            let remaining = taps.get() - 1;
            taps.set(remaining);
            if remaining <= 0 {
                store.push_route(Route::DeveloperTools);
            } else {
                let taps = taps.clone();
                repose_core::timer::scoped_delay_with_key(
                    "about:unlock-reset",
                    Duration::from_secs(2),
                    move || taps.set(TAPS_TO_UNLOCK),
                );
            }
        })
    };

    let sections = vec![
        settings_section(
            l10n::text("setting_about"),
            vec![
                ListItem(
                    l10n::text_with("about_version", &[&version]),
                    None,
                    None,
                    None,
                    None,
                    if taps.get() <= 0 { None } else { Some(unlock) },
                    None,
                    ListItemConfig::default(),
                ),
                ListItem(
                    l10n::text("about_build_info"),
                    Some(build),
                    None,
                    None,
                    None,
                    None,
                    None,
                    ListItemConfig::default(),
                ),
            ],
        ),
        settings_section(
            l10n::text("about_links"),
            vec![
                ListItem(
                    l10n::text("about_source_code"),
                    Some(SOURCE_URL.trim_start_matches("https://").to_owned()),
                    None,
                    None,
                    None,
                    Some(Rc::new(|| open_link(SOURCE_URL))),
                    None,
                    ListItemConfig::default(),
                ),
                ListItem(
                    l10n::text("about_report_bug"),
                    Some(ISSUES_URL.trim_start_matches("https://").to_owned()),
                    None,
                    None,
                    None,
                    Some(Rc::new(|| open_link(ISSUES_URL))),
                    None,
                    ListItemConfig::default(),
                ),
            ],
        ),
    ];
    let body =
        scrolling(
            "about:scroll",
            Column(Modifier::new().fill_max_width().padding_values(
                crate::components::core::pad_hv(Dp::ZERO, crate::theme::spacing::SM),
            ))
            .with_children(sections),
        );
    page(bar, body, None)
}
