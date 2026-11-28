#![recursion_limit = "256"]

mod accounts;
mod app;
mod call_capture;
mod components;
mod drafts;
mod l10n;
mod request;
mod screens;
mod settings;
mod settings_file;
mod store;
#[allow(non_upper_case_globals)]
mod symbols;
mod theme;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let settings = settings_file::load_settings();
    theme::apply_log_level(&settings);
    repose_core::animation::set_reduce_motion(settings.reduce_motion);
    theme::install(
        settings.theme_mode,
        settings.oled_black,
        matches!(settings.app_font, settings::AppFontFamily::GoogleSansFlex),
    );
    l10n::set_locale_tag(settings.language);
    let store = store::Store::new();
    repose_platform::run_desktop_app_with_config(
        move |_sched, _rc| app::root_view(store.clone(), _rc),
        repose_platform::AppConfig {
            window_title: "Mages".into(),
            window_size: (800, 600),
            ..Default::default()
        },
    )
    .expect("could not run Mages");
}
