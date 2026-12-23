use gpui_kit::component::{Theme, ThemeRegistry};
use gpui_kit::App;

/// Theme names as stored in the config file and offered in Settings.
pub const NAMES: [&str; 5] = ["default", "midnight", "sunset", "ocean", "light"];

pub fn init(cx: &mut App) {
    if let Err(e) = ThemeRegistry::global_mut(cx).load_themes_from_str(include_str!("themes.json"))
    {
        log::warn!("Failed to load built-in themes: {e}");
    }
}

/// Unknown names (including the legacy "dark") get the default theme.
pub fn apply(name: &str, cx: &mut App) {
    let themes = ThemeRegistry::global(cx).themes();
    let config = themes
        .get(name.to_ascii_lowercase().as_str())
        .or_else(|| themes.get(NAMES[0]))
        .cloned();
    if let Some(config) = config {
        Theme::update(cx, |theme| theme.apply_config(&config));
    }
}
