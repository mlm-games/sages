use repame_l10n::{Args, Catalog, Translator};
use std::sync::OnceLock;

const EN: &str = include_str!("../../../l10n/en.ron");

static TR: OnceLock<Translator> = OnceLock::new();

fn translator() -> &'static Translator {
    TR.get_or_init(|| {
        let mut tx = Translator::new("en");
        match Catalog::from_ron(EN) {
            Ok(catalog) => {
                tx.add_catalog(catalog);
            }
            Err(e) => log::error!("failed to load en catalog: {e}"),
        }
        tx
    })
}

pub fn text(key: &str) -> String {
    translator()
        .tr(key, &Args::new())
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| key.to_string())
}

pub fn text_with(key: &str, args: &[&str]) -> String {
    translator()
        .tr(key, &Args::positional(args))
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| key.to_string())
}
