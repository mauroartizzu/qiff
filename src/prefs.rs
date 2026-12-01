//! Per-user preferences, stored as a small `key = value` text file (no extra dependencies).
//! Unknown keys and invalid values are ignored so an old or hand-edited file never blocks start-up.

use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
    HighContrastDark,
    HighContrastLight,
}

impl Theme {
    pub const ALL: [Theme; 5] = [
        Theme::System,
        Theme::Light,
        Theme::Dark,
        Theme::HighContrastDark,
        Theme::HighContrastLight,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
            Theme::HighContrastDark => "high-contrast-dark",
            Theme::HighContrastLight => "high-contrast-light",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Theme::System => "Follow the system",
            Theme::Light => "Light",
            Theme::Dark => "Dark",
            Theme::HighContrastDark => "High contrast (dark)",
            Theme::HighContrastLight => "High contrast (light)",
        }
    }
    fn parse(value: &str) -> Option<Theme> {
        Theme::ALL.into_iter().find(|t| t.key() == value)
    }
}

pub const SCALE_RANGE: (f32, f32) = (0.7, 2.5);
pub const FONT_RANGE: (f32, f32) = (9.0, 24.0);
pub const DEFAULT_FONT: f32 = 12.5;

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub theme: Theme,
    /// Whole-interface zoom (Ctrl +/−/0).
    pub ui_scale: f32,
    /// Size of the monospace text in the panes.
    pub font_size: f32,
    pub wrap: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            ui_scale: 1.0,
            font_size: DEFAULT_FONT,
            wrap: false,
        }
    }
}

impl Prefs {
    pub fn parse(text: &str) -> Prefs {
        let mut prefs = Prefs::default();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "theme" => {
                    if let Some(theme) = Theme::parse(value) {
                        prefs.theme = theme;
                    }
                }
                "ui_scale" => {
                    if let Ok(v) = value.parse::<f32>() {
                        if v.is_finite() {
                            prefs.ui_scale = v.clamp(SCALE_RANGE.0, SCALE_RANGE.1);
                        }
                    }
                }
                "font_size" => {
                    if let Ok(v) = value.parse::<f32>() {
                        if v.is_finite() {
                            prefs.font_size = v.clamp(FONT_RANGE.0, FONT_RANGE.1);
                        }
                    }
                }
                "wrap" => {
                    if let Ok(v) = value.parse::<bool>() {
                        prefs.wrap = v;
                    }
                }
                _ => {}
            }
        }
        prefs
    }

    pub fn serialize(&self) -> String {
        format!(
            "# qiff preferences. Edit freely; delete this file to reset.\ntheme = {}\nui_scale = {:.2}\nfont_size = {:.1}\nwrap = {}\n",
            self.theme.key(),
            self.ui_scale,
            self.font_size,
            self.wrap
        )
    }
}

/// `QIFF_CONFIG_DIR` overrides the platform location (used by tests and portable installs).
pub fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("QIFF_CONFIG_DIR") {
        return Some(PathBuf::from(dir));
    }
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    {
        home().map(|h| h.join("Library/Application Support/qiff"))
    }
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("qiff"))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|h| h.join(".config")))
            .map(|d| d.join("qiff"))
    }
}

fn file() -> Option<PathBuf> {
    config_dir().map(|d| d.join("prefs.conf"))
}

pub fn load() -> Prefs {
    file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map(|t| Prefs::parse(&t))
        .unwrap_or_default()
}

/// Writes through a temporary file so a crash cannot leave half a preferences file.
pub fn save(prefs: &Prefs) -> std::io::Result<()> {
    let Some(file) = file() else { return Ok(()) };
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension("conf.tmp");
    std::fs::write(&tmp, prefs.serialize())?;
    std::fs::rename(tmp, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_theme() {
        for theme in Theme::ALL {
            let prefs = Prefs {
                theme,
                ui_scale: 1.25,
                font_size: 14.0,
                wrap: true,
            };
            assert_eq!(Prefs::parse(&prefs.serialize()), prefs);
        }
    }

    #[test]
    fn bad_and_unknown_values_fall_back_or_clamp() {
        let p = Prefs::parse(
            "theme = purple\nui_scale = 99\nfont_size = nan\nwrap = maybe\nzzz = 1\nnonsense",
        );
        assert_eq!(p.theme, Theme::System);
        assert_eq!(p.ui_scale, SCALE_RANGE.1);
        assert_eq!(p.font_size, DEFAULT_FONT);
        assert!(!p.wrap);
    }

    #[test]
    fn saves_and_loads_through_the_config_dir() {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("QIFF_CONFIG_DIR", dir.path());
        let prefs = Prefs {
            theme: Theme::Dark,
            ..Prefs::default()
        };
        save(&prefs).unwrap();
        assert_eq!(load(), prefs);
        std::env::remove_var("QIFF_CONFIG_DIR");
    }
}
