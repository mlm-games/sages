use repose_core::{prelude::*, set_theme_default};
use repose_platform::{AppConfig, run_desktop_app_with_config};
use repose_ui::*;
use repame_l10n::{Args, Catalog, Translator};

const EN: &str = include_str!("../../../l10n/en.ron");

fn translator() -> Translator {
    let mut tx = Translator::new("en");
    match Catalog::from_ron(EN) {
        Ok(catalog) => {
            tx.add_catalog(catalog);
        }
        Err(e) => log::error!("failed to load en catalog: {e}"),
    }
    tx
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let tx = translator();
    match tx.tr("app_name", &Args::new()) {
        Ok(name) => log::info!("l10n ready, app_name={name}"),
        Err(e) => log::error!("l10n lookup failed: {e}"),
    }

    let _ = run_desktop_app_with_config(
        move |_sched, _rc| home(&tx),
        AppConfig {
            window_title: "Mages".into(),
            ..AppConfig::default()
        },
    );
}

fn home(tx: &Translator) -> View {
    set_theme_default(Theme::default());

    let title = tx
        .tr("app_name", &Args::new())
        .unwrap_or_else(|_| "Mages".into())
        .into_owned();

    Column(Modifier::new().fill_max_size().padding(16.0.dp())).child((
        Text(title),
        Text(format!(
            "Rewrite in progress (v{}). Matrix sync is not wired up yet.",
            env!("CARGO_PKG_VERSION")
        )),
    ))
}
