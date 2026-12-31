use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc,
};

use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, TrayIconBuilder, TrayIconEvent};

std::thread_local! {
    static ACTIVE: std::cell::RefCell<Option<std::rc::Rc<AppTray>>> = const {
        std::cell::RefCell::new(None)
    };
}

pub fn set_active(tray: Option<std::rc::Rc<AppTray>>) {
    ACTIVE.with(|slot| *slot.borrow_mut() = tray);
}

pub fn refresh_hidden(unread: u64) {
    ACTIVE.with(|slot| {
        if let Some(tray) = slot.borrow().as_ref() {
            tray.set_unread(unread);
        }
    });
}

#[derive(Clone, Copy)]
pub enum TrayCommand {
    ToggleWindow,
    Quit,
}

const TOGGLE_ID: &str = "toggle";
const QUIT_ID: &str = "quit";

pub struct AppTray {
    icon: tray_icon::TrayIcon,
    base: Vec<u8>,
    shown: AtomicU64,
}

impl AppTray {
    pub fn set_unread(&self, count: u64) {
        if self.shown.swap(count, Ordering::Relaxed) == count {
            return;
        }
        let _ = self.icon.set_icon(Some(create_icon(&self.base, count)));
        let tooltip = if count == 0 {
            "Sages".to_owned()
        } else {
            format!("Sages ({count} unread)")
        };
        let _ = self.icon.set_tooltip(Some(tooltip));
    }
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

        let base = base_rgba();
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Sages")
            .with_icon(create_icon(&base, 0))
            .build()
            .expect("system tray icon could not be created");
        Self {
            icon,
            base,
            shown: AtomicU64::new(0),
        }
    }
}

fn base_rgba() -> Vec<u8> {
    let bytes = include_bytes!("../../../packaging/icon.png");
    image::load_from_memory(bytes)
        .expect("tray icon is a valid image")
        .resize_exact(64, 64, image::imageops::FilterType::Lanczos3)
        .to_rgba8()
        .into_raw()
}

fn create_icon(base: &[u8], count: u64) -> Icon {
    let mut rgba = base.to_vec();
    if count > 0 {
        let cap = crate::theme::limits::UNREAD_BADGE_CAP;
        let label = if count > cap {
            format!("{cap}+")
        } else {
            count.to_string()
        };
        draw_badge(&mut rgba, &label);
    }
    Icon::from_rgba(rgba, 64, 64).expect("tray icon is valid RGBA")
}

fn draw_badge(rgba: &mut [u8], text: &str) {
    let center_x = 46.0_f32;
    let center_y = 46.0_f32;
    for y in 0..64 {
        for x in 0..64 {
            let distance = ((x as f32 - center_x).powi(2) + (y as f32 - center_y).powi(2)).sqrt();
            if distance > 20.0 {
                continue;
            }
            let pixel = (y * 64 + x) * 4;
            let color = if distance > 18.0 {
                [24, 24, 27, 255]
            } else {
                [220, 38, 38, 255]
            };
            rgba[pixel..pixel + 4].copy_from_slice(&color);
        }
    }
    let width = text.len() * 9 + text.len().saturating_sub(1) * 3;
    let start_x = 46 - width / 2;
    let start_y = 38;
    for (index, ch) in text.chars().enumerate() {
        let glyph = digit(ch);
        for (row, bits) in glyph.iter().enumerate() {
            for (column, bit) in bits.bytes().enumerate() {
                if bit != b'1' {
                    continue;
                }
                for dy in 0..3 {
                    for dx in 0..3 {
                        let px = start_x + index * 12 + column * 3 + dx;
                        let py = start_y + row * 3 + dy;
                        if px < 0 || px >= 64 || py < 0 || py >= 64 {
                            continue;
                        }
                        let pixel = (py * 64 + px) * 4;
                        rgba[pixel..pixel + 4].copy_from_slice(&[255, 255, 255, 255]);
                    }
                }
            }
        }
    }
}

fn digit(ch: char) -> [&'static str; 5] {
    match ch {
        '0' => ["111", "101", "101", "101", "111"],
        '1' => ["010", "110", "010", "010", "111"],
        '2' => ["111", "001", "111", "100", "111"],
        '3' => ["111", "001", "111", "001", "111"],
        '4' => ["101", "101", "111", "001", "001"],
        '5' => ["111", "100", "111", "001", "111"],
        '6' => ["111", "100", "111", "101", "111"],
        '7' => ["111", "001", "010", "010", "010"],
        '8' => ["111", "101", "111", "101", "111"],
        '9' => ["111", "101", "111", "001", "111"],
        '+' => ["000", "010", "111", "010", "000"],
        _ => ["000", "000", "000", "000", "000"],
    }
}
