use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use repose_core::prelude::*;
use repose_material::material3::{ListItem, ListItemConfig};
use repose_ui::*;

use crate::screens::layout::{screen_page, toolbar};
use crate::store::{Route, Store};
use crate::{l10n, theme};

const TAPS_TO_UNLOCK: i32 = 7;
const SOURCE_URL: &str = "https://github.com/mlm-games/sages";
const ISSUES_URL: &str = "https://github.com/mlm-games/sages/issues";

fn open_link(url: &str) {
    let _ = crate::platform::open_url(url);
}

pub fn about_screen(store: Rc<Store>) -> View {
    let th = theme();
    let taps = remember_with_key("about:unlock-taps", || Rc::new(Cell::new(TAPS_TO_UNLOCK)));
    let bar = toolbar(&store, l10n::text("setting_about"), Vec::new());
    let version = env!("CARGO_PKG_VERSION").to_owned();
    let platform = std::env::consts::OS.to_owned();
    let git_sha = option_env!("GIT_SHA").unwrap_or("unknown").to_owned();
    let build = format!(
        "{platform} · {}",
        git_sha.chars().take(7).collect::<String>()
    );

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

    let body = Column(Modifier::new().fill_max_size()).child((
        Text(l10n::text("setting_about"))
            .size(th.typography.title_medium)
            .color(th.primary)
            .modifier(
                Modifier::new().padding_values(crate::components::core::pad_hv(
                    theme::spacing::LG,
                    theme::spacing::SM,
                )),
            ),
        ListItem(
            l10n::text_with("about_version", &[&version]),
            None,
            None,
            None,
            None,
            Some(unlock),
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
        Text(l10n::text("about_links"))
            .size(th.typography.title_medium)
            .color(th.primary)
            .modifier(
                Modifier::new().padding_values(crate::components::core::pad_hv(
                    theme::spacing::LG,
                    theme::spacing::SM,
                )),
            ),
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
    ));
    screen_page(bar, body, None)
}
