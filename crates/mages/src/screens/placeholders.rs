use std::rc::Rc;

use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::{IconButton, IconButtonConfig, TopAppBar, TopAppBarConfig};
use repose_ui::*;

use crate::store::{Route, Store};
use crate::symbols::Symbols;
use crate::l10n;

fn route_title(route: &Route) -> String {
    match route {
        Route::Rooms => l10n::text("rooms"),
        Route::Room { name, .. } => name.clone(),
        Route::Thread { room_name, .. } => room_name.clone(),
        Route::Security => l10n::text("security_settings"),
        Route::Discover => l10n::text("discover"),
        Route::Search => l10n::text("search"),
        Route::Spaces => l10n::text("spaces"),
        Route::SpaceDetail { name, .. } => name.clone(),
        Route::SpaceSettings { space_id } => space_id.clone(),
        Route::RoomInfo { room_id } => room_id.clone(),
        Route::MediaGallery { room_id } => room_id.clone(),
        Route::NotificationRules => l10n::text("setting_notification_rules"),
        Route::MediaCache => l10n::text("media_cache"),
        Route::Bookmarks => l10n::text("bookmarks"),
        Route::Wallpaper => l10n::text("setting_chat_wallpaper"),
        Route::RoomWallpaper { .. } => l10n::text("setting_chat_wallpaper"),
        Route::MessageMenu => l10n::text("setting_message_menu_order"),
        Route::QuickReactions => l10n::text("setting_quick_reactions"),
        Route::ImagePackEditor { room_id } => room_id.clone(),
        Route::ForwardPicker { room_id, .. } => room_id.clone(),
    }
}

pub fn placeholder_screen(store: Rc<Store>, route: Route) -> View {
    let title = route_title(&route);
    Column(Modifier::new().fill_max_size()).child((
        TopAppBar(
            Text(title),
            None,
            Some(
                IconButton(
                    Icon(Symbols::arrow_back).size(Sp(24.0)),
                    {
                        let back = store.clone();
                        move || back.pop_route()
                    },
                    IconButtonConfig::default(),
                ),
            ),
            vec![],
            TopAppBarConfig {
                modifier: Modifier::new().fill_max_width(),
                ..Default::default()
            },
        ),
        Box(Modifier::new().fill_max_size().align_items(AlignItems::CENTER).justify_content(JustifyContent::CENTER))
            .child(Text("Not ported yet")),
    ))
}
