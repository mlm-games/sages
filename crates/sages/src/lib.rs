#![recursion_limit = "256"]

mod accounts;
mod app;
#[cfg(target_os = "android")]
mod background_push;
#[cfg(feature = "calls")]
mod call_capture;
mod components;
#[cfg(target_os = "linux")]
mod desktop_push;
#[cfg(all(
    feature = "calls",
    any(target_os = "linux", target_os = "windows", target_os = "macos")
))]
mod desktop_share;
mod drafts;
mod l10n;
mod location;
mod matrix_links;
mod notification_key;
mod notifications;
#[cfg(all(target_arch = "aarch64", target_os = "android"))]
mod outline_atomics;
mod platform;
mod protocol_bridge;
#[cfg(not(target_family = "wasm"))]
mod push_accounts;
mod request;
mod screens;
mod settings;
mod settings_file;
mod store;
#[allow(non_upper_case_globals)]
mod symbols;
mod theme;
#[cfg(target_family = "wasm")]
mod web_push;

#[cfg(all(
    not(target_os = "android"),
    not(target_arch = "wasm32"),
    any(target_os = "linux", target_os = "windows", target_os = "macos")
))]
mod tray;

#[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
pub fn desktop_main() {
    sages_core::init_tracing();
    let store = initialize();
    let pending_link = std::rc::Rc::new(std::cell::RefCell::new(
        std::env::args()
            .skip(1)
            .find_map(|arg| matrix_links::parse(&arg)),
    ));
    let pending_link2 = pending_link.clone();
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    let settings = settings_file::load_settings();
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    let _tray = {
        let (command_tx, command_rx) = std::sync::mpsc::channel();
        let tray = settings
            .enable_tray
            .then(|| std::rc::Rc::new(tray::AppTray::new(command_tx)));
        tray::set_active(tray.clone());
        if tray.is_some() {
            let start_hidden = settings.start_in_tray && pending_link.borrow().is_none();
            repose_platform::set_close_to_tray(true);
            let unread = store.unread_total.clone();
            let command_rx = std::sync::Arc::new(std::sync::Mutex::new(command_rx));
            repose_platform::set_about_to_wait_callback(Box::new(move || {
                static FIRST_FRAME: std::sync::atomic::AtomicBool =
                    std::sync::atomic::AtomicBool::new(true);
                if start_hidden && FIRST_FRAME.swap(false, std::sync::atomic::Ordering::Relaxed) {
                    repose_platform::hide_app_window();
                }
                if !repose_platform::window_is_visible() {
                    tray::refresh_hidden(unread.load(std::sync::atomic::Ordering::Relaxed));
                }
                let Ok(receiver) = command_rx.lock() else {
                    return;
                };
                while let Ok(command) = receiver.try_recv() {
                    match command {
                        tray::TrayCommand::ToggleWindow => {
                            if repose_platform::window_is_visible() {
                                repose_platform::hide_app_window();
                            } else {
                                repose_platform::show_app_window();
                            }
                        }
                        tray::TrayCommand::Quit => std::process::exit(0),
                    }
                }
            }));
        }
        tray
    };
    let store2 = store.clone();
    let tray_view = _tray.clone();
    repose_platform::run_desktop_app_with_config(
        move |sched, rc| {
            let link_can_open = matches!(store2.nav.get().first(), Some(store::Route::Rooms))
                && !store2.adding_account.get();
            if link_can_open && let Some(link) = pending_link2.borrow_mut().take() {
                log::info!("received desktop Matrix link");
                let _ = store2.commands.send(store::Command::OpenMatrixLink(link));
            }
            if let Some(tray) = &tray_view {
                tray.set_unread(store.total_unread.get());
            }
            app::root_view(store.clone(), rc, sched.window_focused)
        },
        repose_platform::AppConfig {
            window_title: "Sages".into(),
            window_size: (800, 600),
            ..Default::default()
        },
    )
    .expect("could not run Sages");
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn wasm_start() -> Result<(), wasm_bindgen::JsValue> {
    if platform::publish_oauth_callback_if_present() {
        return Ok(());
    }
    platform::install_unload_flush();
    let store = initialize();
    repose_platform::web::run_web_app(
        move |sched, rc| {
            if matches!(store.nav.get().first(), Some(store::Route::Rooms))
                && !store.adding_account.get()
                && let Some(link) = web_push::take_link()
            {
                let _ = store.commands.send(store::Command::OpenMatrixLink(link));
            }
            app::root_view(store.clone(), rc, sched.window_focused)
        },
        repose_platform::web::WebOptions::new(None),
    )
}

fn initialize() -> std::rc::Rc<store::Store> {
    let settings = settings_file::load_settings();
    theme::apply_log_level(&settings);
    repose_core::animation::set_reduce_motion(settings.reduce_motion);
    sretch::repose::set_default_options(sretch::repose::ImageOptions::new().crossfade(true));
    theme::install(
        settings.theme_mode,
        settings.oled_black,
        settings.oled_grey_ramp,
        settings.oled_dim_foregrounds,
        settings.dynamic_colors,
        matches!(settings.app_font, settings::AppFontFamily::GoogleSansFlex),
    );
    l10n::set_locale_tag(settings.language);
    #[cfg(target_os = "android")]
    platform::apply_app_icon(settings.app_icon);
    let store = store::Store::new();
    store::register_active_store(&store);
    #[cfg(not(target_family = "wasm"))]
    {
        let notifications = store.notifications.clone();
        let ui_events = store.ui_events.clone();
        repose_platform::add_lifecycle_listener(Box::new(move |state| {
            let at = repose_platform::lifecycle_transition()
                .map(|(_, instant)| instant)
                .unwrap_or_else(web_time::Instant::now);
            if matches!(state, repose_platform::AppLifecycle::Background) {
                notifications.set_visible(None);
            }
            let _ = ui_events.send(match state {
                repose_platform::AppLifecycle::Foreground => store::Event::AppWentToForeground(at),
                repose_platform::AppLifecycle::Background => store::Event::AppWentToBackground(at),
            });
        }));
    }
    store
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn android_main(app: winit::platform::android::activity::AndroidApp) {
    sages_core::init_tracing();
    winit::platform::android::activity::input::set_motion_event_observer(Some(
        repose_platform::android::observe_motion_event,
    ));
    if let Err(error) = platform::initialize_android(&app) {
        log::error!("Android initialization failed: {error}");
        return;
    }
    let store = initialize();
    #[cfg(target_os = "android")]
    platform::register_notification_actions(store.clone());
    if store.booting.get() {
        repose_platform::android::keep_splash_on_screen();
    }
    repose_platform::android::set_external_surface_root(platform::external_surface_root(
        store.clone(),
    ));
    let mut pending_link = None;
    if let Err(error) = repose_platform::android::run_android_app_with_options(
        app,
        move |sched, context| {
            let link_can_open = || {
                matches!(store.nav.get().first(), Some(store::Route::Rooms))
                    && !store.adding_account.get()
            };
            if let Some(link) = platform::take_matrix_link() {
                log::info!("received Android Matrix link");
                pending_link = Some(link);
            }
            for shared in platform::take_shared_intents() {
                log::info!("received shared Android content");
                let _ = store.commands.send(store::Command::SharedIntent(shared));
            }
            if link_can_open()
                && let Some(link) = pending_link.take()
            {
                let _ = store.commands.send(store::Command::OpenMatrixLink(link));
            }
            let content = app::root_view(store.clone(), context, sched.window_focused);
            if pending_link.is_some() {
                repose_core::request_frame();
            }
            let login = matches!(store.current_route(), None | Some(store::Route::Connect));
            platform::layout(content, login)
        },
        Default::default(),
    ) {
        log::error!("could not run Sages: {error}");
    }
}
