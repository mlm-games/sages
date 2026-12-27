use repose_core::{
    Brush, Color, ColorScheme, Dp, FontWeight, LinearGradient, MotionScheme, Shapes, Sp, Theme,
    Typography, set_theme_default, theme,
};
use repose_text::register_font_as;

use crate::settings::ThemeMode;

pub mod spacing {
    use repose_core::Dp;

    pub const XS: Dp = Dp(4.0);
    pub const SM: Dp = Dp(8.0);
    pub const MD: Dp = Dp(12.0);
    pub const LG: Dp = Dp(16.0);
    pub const XL: Dp = Dp(24.0);
    pub const XXL: Dp = Dp(32.0);
}

pub mod sizes {
    use repose_core::Dp;

    pub const AVATAR_SMALL: Dp = Dp(36.0);
    pub const AVATAR_MEDIUM: Dp = Dp(48.0);
    pub const AVATAR_LARGE: Dp = Dp(64.0);
    pub const ICON_SMALL: Dp = Dp(16.0);
    pub const ICON_MEDIUM: Dp = Dp(24.0);
    pub const ICON_LARGE: Dp = Dp(40.0);
    pub const TOUCH_TARGET: Dp = Dp(48.0);
}

pub mod limits {
    pub const PREVIEW_CHARS_LONG: usize = 150;
    pub const PREVIEW_CHARS_MEDIUM: usize = 100;
    pub const PREVIEW_CHARS_SHORT: usize = 80;
    pub const UNREAD_BADGE_CAP: u64 = 99;
}

pub const VERIFIED: Color = Color(0x4C, 0xAF, 0x50, 0xFF);

pub fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let c = |x: u8, y: u8| {
        (x as f32 * (1.0 - t) + y as f32 * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color(c(a.0, b.0), c(a.1, b.1), c(a.2, b.2), c(a.3, b.3))
}

#[derive(Clone, Copy)]
pub struct BubbleColors {
    pub container: Color,
    pub content: Color,
}

const SENT_SURFACE_MIX: f32 = 0.45;

pub fn message_bubble_colors(
    colors: &repose_core::ColorScheme,
    is_mine: bool,
    redacted: bool,
) -> BubbleColors {
    if redacted {
        BubbleColors {
            container: colors.surface_variant.with_alpha_f32(0.6),
            content: colors.on_surface_variant,
        }
    } else if is_mine {
        BubbleColors {
            container: lerp_color(colors.primary_container, colors.surface, SENT_SURFACE_MIX),
            content: colors.on_primary_container,
        }
    } else {
        BubbleColors {
            container: colors.surface_container_high,
            content: colors.on_surface,
        }
    }
}

pub fn code_background() -> Color {
    Color::from_hex("#808080").with_alpha_f32(0.18)
}

pub const FONT_GOOGLE_SANS_FLEX: &str = "Google Sans Flex";

pub fn login_background() -> Brush {
    let colors = theme();
    LinearGradient::vertical(colors.surface_container_lowest, colors.surface_container)
}

const GOOGLE_SANS_FLEX: &[u8] = include_bytes!("../assets/fonts/google_sans_flex.ttf");

pub fn install(
    theme_mode: ThemeMode,
    oled_black: bool,
    oled_grey_ramp: bool,
    dim_foregrounds: bool,
    dynamic_colors: bool,
    app_font_google_sans: bool,
) {
    repose_text::register_font_data(GOOGLE_SANS_FLEX);
    if app_font_google_sans {
        let _ = register_font_as(GOOGLE_SANS_FLEX, "Open Sans");
    }
    let dark = resolve_dark(theme_mode, system_is_dark());
    #[cfg(target_os = "android")]
    set_android_bar_icons(dark);
    set_theme_default(theme_for(
        dark,
        oled_black,
        oled_grey_ramp,
        dim_foregrounds,
        dynamic_colors,
    ));
}

pub fn apply_log_level(settings: &crate::settings::Settings) {
    let level = match settings.developer_log_level.as_str() {
        "Verbose" => log::LevelFilter::Trace,
        "Debug" => log::LevelFilter::Debug,
        "Warn" => log::LevelFilter::Warn,
        "Error" | "Assert" => log::LevelFilter::Error,
        _ => log::LevelFilter::Info,
    };
    log::set_max_level(level);
    #[cfg(not(target_family = "wasm"))]
    {
        let tracing_level = match settings.developer_log_level.as_str() {
            "Verbose" => sages_core::LogLevel::Trace,
            "Debug" => sages_core::LogLevel::Debug,
            "Warn" => sages_core::LogLevel::Warn,
            "Error" | "Assert" => sages_core::LogLevel::Error,
            _ => sages_core::LogLevel::Info,
        };
        let packs = settings
            .developer_trace_log_packs
            .split(',')
            .filter_map(sages_core::TraceLogPacks::from_key)
            .collect();
        sages_core::init_logging(sages_core::TracingConfiguration {
            log_level: tracing_level,
            trace_log_packs: packs,
            extra_targets: vec!["sages".to_owned()],
        });
    }
}

pub fn apply(settings: &crate::settings::Settings) {
    apply_log_level(settings);
    repose_core::animation::set_reduce_motion(settings.reduce_motion);
    crate::l10n::set_locale_tag(settings.language);
    #[cfg(not(any(target_os = "android", target_family = "wasm")))]
    repose_core::locals::set_ui_scale_default(repose_core::locals::UiScale(
        settings.ui_scale_index.clamp(0, 3) as f32 + 1.0,
    ));
    let dark = resolve_dark(settings.theme_mode, system_is_dark());
    #[cfg(target_os = "android")]
    {
        set_android_bar_icons(dark);
        crate::platform::apply_app_icon(settings.app_icon);
    }
    set_theme_default(theme_for(
        dark,
        settings.oled_black,
        settings.oled_grey_ramp,
        settings.oled_dim_foregrounds,
        settings.dynamic_colors,
    ));
}

pub fn resolve_dark(mode: ThemeMode, system_dark: bool) -> bool {
    match mode {
        ThemeMode::System => system_dark,
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
    }
}

#[cfg(target_os = "android")]
fn dynamic_base(dark: bool) -> Option<ColorScheme> {
    rlobkit_app_events::theme::last_theme().map(|palette| {
        dynamic_scheme(
            if dark {
                mage_dark_scheme()
            } else {
                mage_light_scheme()
            },
            palette,
        )
    })
}

#[cfg(not(target_os = "android"))]
fn dynamic_base(_dark: bool) -> Option<ColorScheme> {
    None
}

#[cfg(target_os = "android")]
fn dynamic_scheme(
    mut scheme: ColorScheme,
    palette: rlobkit_app_events::theme::ThemeColors,
) -> ColorScheme {
    let mut fields: Vec<&mut Color> = vec![
        &mut scheme.primary,
        &mut scheme.on_primary,
        &mut scheme.primary_container,
        &mut scheme.on_primary_container,
        &mut scheme.secondary,
        &mut scheme.on_secondary,
        &mut scheme.secondary_container,
        &mut scheme.on_secondary_container,
        &mut scheme.tertiary,
        &mut scheme.on_tertiary,
        &mut scheme.tertiary_container,
        &mut scheme.on_tertiary_container,
        &mut scheme.error,
        &mut scheme.on_error,
        &mut scheme.error_container,
        &mut scheme.on_error_container,
        &mut scheme.background,
        &mut scheme.on_background,
        &mut scheme.surface,
        &mut scheme.on_surface,
        &mut scheme.surface_variant,
        &mut scheme.on_surface_variant,
        &mut scheme.surface_container_lowest,
        &mut scheme.surface_container_low,
        &mut scheme.surface_container,
        &mut scheme.surface_container_high,
        &mut scheme.surface_container_highest,
        &mut scheme.surface_bright,
        &mut scheme.surface_dim,
        &mut scheme.surface_tint,
        &mut scheme.inverse_surface,
        &mut scheme.inverse_on_surface,
        &mut scheme.inverse_primary,
        &mut scheme.outline,
        &mut scheme.outline_variant,
        &mut scheme.scrim,
        &mut scheme.shadow,
        &mut scheme.focus,
    ];
    for (field, rgba) in fields.iter_mut().zip(palette.rgba.iter()) {
        **field = Color(rgba[0], rgba[1], rgba[2], rgba[3]);
    }
    scheme
}

pub fn theme_for(
    dark: bool,
    oled_black: bool,
    oled_grey_ramp: bool,
    dim_foregrounds: bool,
    dynamic_colors: bool,
) -> Theme {
    let mut colors = if dynamic_colors {
        match dynamic_base(dark) {
            Some(scheme) => scheme,
            None if dark => mage_dark_scheme(),
            None => mage_light_scheme(),
        }
    } else if dark {
        mage_dark_scheme()
    } else {
        mage_light_scheme()
    };
    if dark && oled_black {
        if dim_foregrounds {
            // Pure white on black is the worst case for AMOLED burn-in; these keep
            // AAA contrast against black while cutting the brightest pixels.
            colors.on_background = Color(0xA9, 0xA9, 0xA9, 0xFF);
            colors.on_surface = Color(0xA9, 0xA9, 0xA9, 0xFF);
            colors.on_surface_variant = Color(0xA1, 0xA1, 0xA1, 0xFF);
        }
        colors.background = Color::BLACK;
        colors.surface = Color::BLACK;
        colors.surface_dim = Color::BLACK;
        colors.surface_container_lowest = Color::BLACK;
        colors.scrim = Color::BLACK;
        let grey = |v| Color(v, v, v, 255);
        if oled_grey_ramp {
            colors.surface_bright = grey(0x1A);
            colors.surface_container_low = grey(0x0A);
            colors.surface_container = grey(0x12);
            colors.surface_container_high = grey(0x1A);
            colors.surface_container_highest = grey(0x22);
            colors.surface_variant = grey(0x12);
            colors.outline = grey(0x2E);
            colors.outline_variant = grey(0x1A);
        } else {
            colors.surface_bright = Color::BLACK;
            colors.surface_container_low = Color::BLACK;
            colors.surface_container = Color::BLACK;
            colors.surface_container_high = Color::BLACK;
            colors.surface_container_highest = Color::BLACK;
            colors.surface_variant = grey(0x0C);
            colors.outline = grey(0x3A);
            colors.outline_variant = grey(0x24);
        }
    }
    themed(colors)
}

fn themed(colors: ColorScheme) -> Theme {
    let mut typography = Typography::default();
    typography.headline_large.font_weight = FontWeight::BOLD.0;
    typography.title_large.font_weight = FontWeight::SEMI_BOLD.0;
    typography.body_large.letter_spacing = Sp(0.5);
    Theme {
        typography,
        motion: MotionScheme::expressive(),
        focus: colors.focus,
        scrollbar_track: Color::TRANSPARENT,
        scrollbar_thumb: colors.outline.with_alpha(179),
        button_bg: colors.primary,
        button_bg_hover: colors.primary_container,
        button_bg_pressed: colors.secondary_container,
        shapes: Shapes {
            extra_large: Dp(24.0),
            ..Default::default()
        },
        colors,
        ..Default::default()
    }
}

#[cfg(target_os = "android")]
pub use crate::platform::system_is_dark;

#[cfg(target_os = "android")]
fn set_android_bar_icons(dark: bool) {
    use rlobkit_app_events::system_bars::{BarIcons, set_bar_icons};
    set_bar_icons(if dark {
        BarIcons::Light
    } else {
        BarIcons::Dark
    });
}

#[cfg(target_family = "wasm")]
pub fn system_is_dark() -> bool {
    js_sys::eval("window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches")
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
}

#[cfg(not(any(target_os = "android", target_family = "wasm")))]
pub fn system_is_dark() -> bool {
    fn out_is_dark(cmd: &mut std::process::Command) -> Option<bool> {
        let out = cmd.output().ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
        Some(text.contains("prefer-dark") || text.contains("breeze-dark") || text.contains("dark"))
    }

    fn gsettings_scheme_is_dark() -> Option<bool> {
        let out = std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "color-scheme"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
        if text.contains("prefer-dark") {
            Some(true)
        } else if text.contains("prefer-light") {
            Some(false)
        } else {
            None
        }
    }

    if let Ok(gtk) = std::env::var("GTK_THEME") {
        let lower = gtk.to_lowercase();
        if lower.contains("dark") {
            return true;
        }
    }
    if let Some(dark) = gsettings_scheme_is_dark() {
        return dark;
    }
    if let Some(dark) = out_is_dark(std::process::Command::new("kreadconfig5").args([
        "--group",
        "Colors:General",
        "--key",
        "ColorScheme",
    ])) {
        return dark;
    }
    if let Some(dark) = out_is_dark(std::process::Command::new("kreadconfig6").args([
        "--group",
        "Colors:General",
        "--key",
        "ColorScheme",
    ])) {
        return dark;
    }
    true
}

fn mage_dark_scheme() -> ColorScheme {
    let mut scheme = ColorScheme::dark();
    scheme.primary = Color::from_hex("#D0BCFF");
    scheme.on_primary = Color::from_hex("#381E72");
    scheme.surface_tint = Color::from_hex("#D0BCFF");
    scheme.outline = Color::from_hex("#938F99");
    scheme.outline_variant = Color::from_hex("#49454F");
    scheme.inverse_surface = Color::from_hex("#E6E0E9");
    scheme.inverse_on_surface = Color::from_hex("#323036");
    scheme.inverse_primary = Color::from_hex("#6750A4");
    scheme.on_secondary = Color::from_hex("#332D41");
    scheme.on_tertiary = Color::from_hex("#492532");
    scheme.secondary = Color::from_hex("#CCC2DC");
    scheme.tertiary = Color::from_hex("#EFB8C8");

    scheme.surface = Color::from_hex("#1A1C1E");
    scheme.on_surface = Color::from_hex("#E2E2E6");
    scheme.surface_variant = Color::from_hex("#44474E");
    scheme.on_surface_variant = Color::from_hex("#C4C6D0");

    scheme.surface_bright = Color::from_hex("#38393E");
    scheme.surface_dim = Color::from_hex("#121318");
    scheme.surface_container_lowest = Color::from_hex("#0C0E13");
    scheme.surface_container_low = Color::from_hex("#1A1C22");
    scheme.surface_container = Color::from_hex("#1E2025");
    scheme.surface_container_high = Color::from_hex("#282A2F");
    scheme.surface_container_highest = Color::from_hex("#33353A");

    scheme.background = Color::from_hex("#0F1114");
    scheme.on_background = Color::from_hex("#E2E2E6");
    scheme.primary_container = Color::from_hex("#4F378B");
    scheme.on_primary_container = Color::from_hex("#EADDFF");
    scheme.secondary_container = Color::from_hex("#36424C");
    scheme.on_secondary_container = Color::from_hex("#DCE7F1");
    scheme.tertiary_container = Color::from_hex("#633B48");
    scheme.on_tertiary_container = Color::from_hex("#FFD8E4");
    scheme
}

fn mage_light_scheme() -> ColorScheme {
    let mut scheme = ColorScheme::light();
    scheme.primary = Color::from_hex("#6650A4");
    scheme.on_primary = Color::WHITE;
    scheme.surface_tint = Color::from_hex("#6650A4");
    scheme.outline = Color::from_hex("#79747E");
    scheme.outline_variant = Color::from_hex("#CAC4D0");
    scheme.inverse_surface = Color::from_hex("#323036");
    scheme.inverse_on_surface = Color::from_hex("#F5EFF7");
    scheme.inverse_primary = Color::from_hex("#D0BCFF");
    scheme.on_secondary = Color::WHITE;
    scheme.on_tertiary = Color::WHITE;
    scheme.secondary = Color::from_hex("#625B71");
    scheme.tertiary = Color::from_hex("#7D5260");

    scheme.surface = Color::from_hex("#FDF8FF");
    scheme.on_surface = Color::from_hex("#1C1B1F");
    scheme.surface_variant = Color::from_hex("#E7E0EB");
    scheme.on_surface_variant = Color::from_hex("#49454E");

    scheme.surface_bright = Color::from_hex("#FDF8FF");
    scheme.surface_dim = Color::from_hex("#DDD8E0");
    scheme.surface_container_lowest = Color::from_hex("#FFFFFF");
    scheme.surface_container_low = Color::from_hex("#F7F2FA");
    scheme.surface_container = Color::from_hex("#F3EDF7");
    scheme.surface_container_high = Color::from_hex("#ECE6F0");
    scheme.surface_container_highest = Color::from_hex("#E6E0E9");

    scheme.background = Color::from_hex("#FAFAFC");
    scheme.on_background = Color::from_hex("#1C1B1F");
    scheme.primary_container = Color::from_hex("#EADDFF");
    scheme.on_primary_container = Color::from_hex("#21005D");
    scheme.secondary_container = Color::from_hex("#DDE6EE");
    scheme.on_secondary_container = Color::from_hex("#1B2732");
    scheme.tertiary_container = Color::from_hex("#FFD8E4");
    scheme.on_tertiary_container = Color::from_hex("#31111D");
    scheme
}
