use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

const CONFIG_FILENAME: &str = "export_config.json";

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    #[serde(alias = "syft")]
    pub export: ExportConfig,
    /// The saved Roman-script face; `None` keeps the platform's own UI face.
    pub latin_font: Option<String>,
    /// The Han face, used as the fallback for CJK characters.
    pub han_font: Option<String>,
    /// `auto`, `light` or `dark`. `auto` follows the system.
    pub theme: String,
    /// The desktop quick widget and what the close button does.
    pub quick: QuickConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            export: ExportConfig::default(),
            latin_font: None,
            han_font: None,
            theme: "auto".to_string(),
            quick: QuickConfig::default(),
        }
    }
}

/// What the window's close button does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloseAction {
    /// Quit the process outright.
    Quit,
    /// Hide the window and leave the tray icon behind.
    Tray,
}

/// Size of the collapsed desktop icon, for different display resolutions.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QuickSize {
    Small,
    Medium,
    Large,
}

impl QuickSize {
    /// Edge of the visible card, in CSS pixels.
    pub fn card_css(self) -> i32 {
        match self {
            QuickSize::Small => 36,
            QuickSize::Medium => 48,
            QuickSize::Large => 60,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct QuickConfig {
    /// Master switch for the whole desktop quick widget.
    pub enabled: bool,
    /// Show the collapsed icon on the desktop. When off, the tray is the only
    /// entry point and opens the input bar directly.
    pub icon_visible: bool,
    pub close_action: CloseAction,
    pub icon_size: QuickSize,
    /// Opacity of the floating widget, in percent (40..=100).
    pub opacity: u8,
}

impl Default for QuickConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            icon_visible: true,
            close_action: CloseAction::Tray,
            icon_size: QuickSize::Medium,
            opacity: 100,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportConfig {
    pub target: String,
    pub output_path: String,
    pub mode: String,
    pub kicad_mode: String,
    pub merge: bool,
    pub append: bool,
    pub library_name: String,
    pub parallel: usize,
    pub continue_on_error: bool,
    pub lcsc_english: bool,
    pub force: bool,
    /// Export into an Altium integrated library package instead of loose files.
    pub libpkg: bool,
    /// Where a new package goes; empty falls back to the executable's folder.
    pub libpkg_dir: String,
    pub libpkg_name: String,
    /// An existing `.LibPkg` to export into; empty means create one.
    pub libpkg_existing: String,
}

impl Default for ExportConfig {
    fn default() -> Self {
        Self {
            target: "altium".to_string(),
            output_path: "export".to_string(),
            mode: "full".to_string(),
            kicad_mode: "full".to_string(),
            merge: false,
            append: false,
            library_name: "SeExMerged".to_string(),
            parallel: 4,
            continue_on_error: false,
            lcsc_english: false,
            force: false,
            libpkg: false,
            libpkg_dir: String::new(),
            libpkg_name: crate::libpkg::DEFAULT_PACKAGE_NAME.to_string(),
            libpkg_existing: String::new(),
        }
    }
}

impl AppConfig {
    fn config_path() -> PathBuf {
        ProjectDirs::from("com", "ref42", "SeExEgui")
            .map(|dirs| dirs.config_dir().join(CONFIG_FILENAME))
            .or_else(|| {
                std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|d| d.join(CONFIG_FILENAME)))
            })
            .unwrap_or_else(|| PathBuf::from(CONFIG_FILENAME))
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        match fs::read_to_string(&path) {
            Ok(content) => serde_json::from_str(&content).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(content) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, content);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_config_without_quick_uses_defaults() {
        let json = r#"{"theme":"light","export":{},"latin_font":null,"han_font":null}"#;
        let config: AppConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.theme, "light");
        assert!(config.quick.enabled);
        assert!(config.quick.icon_visible);
        assert_eq!(config.quick.close_action, CloseAction::Tray);
        assert_eq!(config.quick.icon_size, QuickSize::Medium);
        assert_eq!(config.quick.opacity, 100);
    }

    #[test]
    fn quick_config_round_trips() {
        let mut config = AppConfig::default();
        config.quick.enabled = false;
        config.quick.close_action = CloseAction::Quit;
        config.quick.icon_size = QuickSize::Large;
        config.quick.opacity = 70;
        let json = serde_json::to_string(&config).unwrap();
        let back: AppConfig = serde_json::from_str(&json).unwrap();
        assert!(!back.quick.enabled);
        assert_eq!(back.quick.close_action, CloseAction::Quit);
        assert_eq!(back.quick.icon_size, QuickSize::Large);
        assert_eq!(back.quick.opacity, 70);
    }

    #[test]
    fn icon_sizes_are_ordered() {
        assert_eq!(QuickSize::Small.card_css(), 36);
        assert_eq!(QuickSize::Medium.card_css(), 48);
        assert_eq!(QuickSize::Large.card_css(), 60);
    }
}
