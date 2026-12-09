use repame_l10n::{Args, Catalog, Translator};
use std::sync::{OnceLock, RwLock};

const CATALOGS: &[(&str, &str)] = &[
    ("ar", include_str!("../../../l10n/ar.ron")),
    ("cs", include_str!("../../../l10n/cs.ron")),
    ("de", include_str!("../../../l10n/de.ron")),
    ("el", include_str!("../../../l10n/el.ron")),
    ("en", include_str!("../../../l10n/en.ron")),
    ("es", include_str!("../../../l10n/es.ron")),
    ("fa", include_str!("../../../l10n/fa.ron")),
    ("fi", include_str!("../../../l10n/fi.ron")),
    ("fr", include_str!("../../../l10n/fr.ron")),
    ("he", include_str!("../../../l10n/he.ron")),
    ("hr", include_str!("../../../l10n/hr.ron")),
    ("hu", include_str!("../../../l10n/hu.ron")),
    ("id", include_str!("../../../l10n/id.ron")),
    ("it", include_str!("../../../l10n/it.ron")),
    ("iw", include_str!("../../../l10n/iw.ron")),
    ("ja", include_str!("../../../l10n/ja.ron")),
    ("ko", include_str!("../../../l10n/ko.ron")),
    ("nl", include_str!("../../../l10n/nl.ron")),
    ("pl", include_str!("../../../l10n/pl.ron")),
    ("pt", include_str!("../../../l10n/pt.ron")),
    ("ru", include_str!("../../../l10n/ru.ron")),
    ("sv", include_str!("../../../l10n/sv.ron")),
    ("tr", include_str!("../../../l10n/tr.ron")),
    ("uk", include_str!("../../../l10n/uk.ron")),
    ("vi", include_str!("../../../l10n/vi.ron")),
    ("zh", include_str!("../../../l10n/zh.ron")),
    ("zh-TW", include_str!("../../../l10n/zh-TW.ron")),
];

static TR: OnceLock<RwLock<Translator>> = OnceLock::new();

fn translator() -> &'static RwLock<Translator> {
    TR.get_or_init(|| {
        let mut tx = Translator::new("en");
        for (id, raw) in CATALOGS {
            match Catalog::from_ron(raw) {
                Ok(catalog) => {
                    tx.add_catalog(catalog);
                }
                Err(e) => log::error!("failed to load {id} catalog: {e}"),
            }
        }
        RwLock::new(tx)
    })
}

fn language_tag(language: crate::settings::AppLanguage) -> Option<&'static str> {
    use crate::settings::AppLanguage as L;
    match language {
        L::System => None,
        L::English => Some("en"),
        L::Spanish => Some("es"),
        L::Arabic => Some("ar"),
        L::Czech => Some("cs"),
        L::German => Some("de"),
        L::Greek => Some("el"),
        L::Persian => Some("fa"),
        L::Finnish => Some("fi"),
        L::French => Some("fr"),
        L::Croatian => Some("hr"),
        L::Hungarian => Some("hu"),
        L::Indonesian => Some("id"),
        L::Italian => Some("it"),
        L::Hebrew => Some("he"),
        L::Japanese => Some("ja"),
        L::Korean => Some("ko"),
        L::Dutch => Some("nl"),
        L::Polish => Some("pl"),
        L::Portuguese => Some("pt"),
        L::Russian => Some("ru"),
        L::Swedish => Some("sv"),
        L::Turkish => Some("tr"),
        L::Ukrainian => Some("uk"),
        L::Vietnamese => Some("vi"),
        L::ChineseSimplified => Some("zh"),
        L::ChineseTraditional => Some("zh-TW"),
    }
}

pub fn set_locale_tag(language: crate::settings::AppLanguage) {
    let mut guard = translator().write().unwrap();
    match language_tag(language) {
        Some(tag) => guard.set_locale(tag),
        None => {
            let prefs = std::env::var("LANGUAGE")
                .ok()
                .or_else(|| std::env::var("LC_ALL").ok())
                .or_else(|| std::env::var("LANG").ok())
                .unwrap_or_else(|| "en".to_string());
            let tags: Vec<&str> = prefs
                .split(':')
                .map(|t| t.split(['.', '@']).next().unwrap_or("en"))
                .filter(|t| !t.is_empty())
                .collect();
            let _ = guard.set_locale_from(if tags.is_empty() { &["en"] } else { &tags });
        }
    }
    let resolved = guard.locale().to_string();
    drop(guard);
    repose_core::locals::set_locale_default(resolved);
}

pub fn tag_for(language: crate::settings::AppLanguage) -> String {
    if let Some(tag) = language_tag(language) {
        return tag.to_string();
    }
    std::env::var("LANG")
        .ok()
        .and_then(|value| {
            value
                .split(['.', '@'])
                .next()
                .map(str::to_string)
                .filter(|tag| !tag.is_empty())
        })
        .unwrap_or_else(|| "en".to_string())
}

pub fn text(key: &str) -> String {
    translator()
        .read()
        .unwrap()
        .tr(key, &Args::new())
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| key.to_string())
}

pub fn text_with(key: &str, args: &[&str]) -> String {
    translator()
        .read()
        .unwrap()
        .tr(key, &Args::positional(args))
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| key.to_string())
}

pub fn text_count(key: &str, count: u64) -> String {
    let formatted = count.to_string();
    translator()
        .read()
        .unwrap()
        .trn(key, count, &Args::positional(&[&formatted]))
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| key.to_string())
}
