use std::sync::mpsc;

use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, TrayIconBuilder, TrayIconEvent};

#[derive(Clone, Copy)]
pub enum TrayCommand {
    ToggleWindow,
    Quit,
}

const TOGGLE_ID: &str = "toggle";
const QUIT_ID: &str = "quit";

pub struct AppTray {
    _icon: tray_icon::TrayIcon,
}

impl AppTray {
    pub fn new(command_tx: mpsc::Sender<TrayCommand>) -> Self {
        let menu = Menu::new();
        let toggle = MenuItem::with_id(MenuId::new(TOGGLE_ID), "Show/Hide", true, None);
        let quit = MenuItem::with_id(MenuId::new(QUIT_ID), "Quit", true, None);
        let _ = menu.append_items(&[&toggle, &PredefinedMenuItem::separator(), &quit]);

        let menu_tx = command_tx.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
            let command = match event.id().as_ref() {
                TOGGLE_ID => TrayCommand::ToggleWindow,
                QUIT_ID => TrayCommand::Quit,
                _ => return,
            };
            let _ = menu_tx.send(command);
            crate::platform::wake_event_loop();
        })));
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    ..
                }
            ) {
                let _ = command_tx.send(TrayCommand::ToggleWindow);
                crate::platform::wake_event_loop();
            }
        }));

        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Sages")
            .with_icon(create_icon())
            .build()
            .expect("system tray icon could not be created");
        Self { _icon: icon }
    }
}

fn create_icon() -> Icon {
    let bytes = include_bytes!("../../../packaging/icon.png");
    let image = image::load_from_memory(bytes)
        .expect("tray icon is a valid image")
        .resize_exact(64, 64, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let (width, height) = image.dimensions();
    Icon::from_rgba(image.into_raw(), width, height).expect("tray icon is valid RGBA")
}
