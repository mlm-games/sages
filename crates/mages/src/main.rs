#![recursion_limit = "256"]

mod accounts;
mod app;
mod components;
mod l10n;
mod screens;
mod store;
#[allow(non_upper_case_globals)]
mod symbols;
mod theme;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    theme::install();
    let store = store::Store::new();
    let _ = repose_platform::run_desktop_app_with_config(
        move |_sched, _rc| app::root_view(store.clone(), _rc),
        repose_platform::AppConfig {
            window_title: "Mages".into(),
            ..Default::default()
        },
    );
}
