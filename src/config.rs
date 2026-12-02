use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

const CONFIG_FILENAME: &str = "export_config.json";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineWidth {
    /// Smallest stroke, for compact layouts.
    Thin,
    /// The default Altium body width.
    Medium,
    /// A heavier outline.
    Thick,
}

impl LineWidth {
    /// The Altium LINEWIDTH index the SchLib writer stores.
    pub fn index(self) -> i32 {
        match self {
            LineWidth::Thin => 0,
            LineWidth::Medium => 1,
            LineWidth::Thick => 2,
        }
    }
}

/// Altium schematic coordinates are 10-mil "symbol units": a 100 mil pin is
/// stored as 10 units, 300 mil as 30 units.
pub const MILS_PER_SYMBOL_UNIT: f64 = 10.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResistorStyle {
    /// IEC / GB rectangular body.
    Rectangle,
    /// ANSI zig-zag body.
    Zigzag,
}

/// Schematic-symbol visual settings that flow from the Settings page into every
/// Altium SchLib export. Colours are stored as `[R, G, B]` so the JSON reads as
/// `#RRGGBB`-adjacent integers.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SymbolConfig {
    /// Body shape used for simple two-pin resistors.
    pub resistor_style: ResistorStyle,
    /// Outline (stroke) colour of the body rectangle and graphics.
    pub stroke_color: [u8; 3],
    /// Label/designator text colour.
    pub text_color: [u8; 3],
    /// Whether the body is filled. When `false` the symbol is transparent.
    pub fill_enabled: bool,
    /// Body fill colour, used only when `fill_enabled` is `true`.
    pub fill_color: [u8; 3],
    /// Line thickness of body and graphic elements.
    pub line_width: LineWidth,
    /// Whether a small locating dot is drawn at the component origin.
    pub show_origin_dot: bool,
    /// Colour of the locating dot.
    pub origin_dot_color: [u8; 3],
    /// Pin colour, applied to every pin the symbol has.
    pub pin_color: [u8; 3],
    /// Pin length in Altium symbol units (1 unit = 10 mil). The UI offers
    /// 100/200/250/300 mil; 0 keeps the source length each pin already carries.
    pub pin_length: f64,
}

impl Default for SymbolConfig {
    fn default() -> Self {
        Self {
            resistor_style: ResistorStyle::Rectangle,
            stroke_color: [0, 0, 0],
            text_color: [0, 0, 0],
            fill_enabled: true,
            fill_color: [255, 255, 224],
            line_width: LineWidth::Medium,
            show_origin_dot: false,
            origin_dot_color: [200, 0, 0],
            pin_color: [0, 0, 0],
            pin_length: 0.0,
        }
    }
}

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
    /// Schematic-symbol visual settings for Altium exports.
    pub symbol: SymbolConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            export: ExportConfig::default(),
            latin_font: None,
            han_font: None,
            theme: "auto".to_string(),
            quick: QuickConfig::default(),
            symbol: SymbolConfig::default(),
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
            library_name: "LcscSeekToolsMerged".to_string(),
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
        ProjectDirs::from("com", "ref42", "LcscSeekTools")
            .map(|dirs| dirs.config_dir().join(CONFIG_FILENAME))
            .or_else(|| {
                std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|d| d.join(CONFIG_FILENAME)))
            })
            .unwrap_or_else(|| PathBuf::from(CONFIG_FILENAME))
    }

    /// Where the pre-rename release kept its settings. Only read once, so an
    /// upgrade keeps the user's export paths and symbol style instead of
    /// resetting them; new installs never write here.
    fn legacy_config_path() -> Option<PathBuf> {
        ProjectDirs::from("com", "ref42", "SeExEgui")
            .map(|dirs| dirs.config_dir().join(CONFIG_FILENAME))
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(content) = fs::read_to_string(&path) {
            return serde_json::from_str(&content).unwrap_or_default();
        }
        if let Some(legacy) = Self::legacy_config_path() {
            if let Ok(content) = fs::read_to_string(&legacy) {
                let config: Self = serde_json::from_str(&content).unwrap_or_default();
                config.save();
                return config;
            }
        }
        Self::default()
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

    #[test]
    fn legacy_config_without_symbol_uses_defaults() {
        let json = r#"{"theme":"light","export":{},"latin_font":null,"han_font":null}"#;
        let config: AppConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.symbol.stroke_color, [0, 0, 0]);
        assert_eq!(config.symbol.resistor_style, ResistorStyle::Rectangle);
        assert!(config.symbol.fill_enabled);
        assert_eq!(config.symbol.fill_color, [255, 255, 224]);
        assert_eq!(config.symbol.line_width, LineWidth::Medium);
        assert!(!config.symbol.show_origin_dot);
        assert_eq!(config.symbol.pin_color, [0, 0, 0]);
        assert_eq!(config.symbol.pin_length, 0.0);
    }

    #[test]
    fn symbol_config_round_trips() {
        let mut config = AppConfig::default();
        config.symbol.resistor_style = ResistorStyle::Zigzag;
        config.symbol.stroke_color = [255, 0, 0];
        config.symbol.text_color = [0, 0, 255];
        config.symbol.fill_enabled = false;
        config.symbol.fill_color = [128, 128, 128];
        config.symbol.line_width = LineWidth::Thick;
        config.symbol.show_origin_dot = false;
        config.symbol.origin_dot_color = [0, 200, 0];
        config.symbol.pin_color = [100, 100, 100];
        config.symbol.pin_length = 20.0;
        let json = serde_json::to_string(&config).unwrap();
        let back: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.symbol.resistor_style, ResistorStyle::Zigzag);
        assert_eq!(back.symbol.stroke_color, [255, 0, 0]);
        assert_eq!(back.symbol.text_color, [0, 0, 255]);
        assert!(!back.symbol.fill_enabled);
        assert_eq!(back.symbol.fill_color, [128, 128, 128]);
        assert_eq!(back.symbol.line_width, LineWidth::Thick);
        assert!(!back.symbol.show_origin_dot);
        assert_eq!(back.symbol.origin_dot_color, [0, 200, 0]);
        assert_eq!(back.symbol.pin_color, [100, 100, 100]);
        assert_eq!(back.symbol.pin_length, 20.0);
    }

    #[test]
    fn line_width_indices_are_ordered() {
        assert_eq!(LineWidth::Thin.index(), 0);
        assert_eq!(LineWidth::Medium.index(), 1);
        assert_eq!(LineWidth::Thick.index(), 2);
    }

    #[test]
    fn pin_length_mil_options_map_to_symbol_units() {
        assert_eq!(100.0 / MILS_PER_SYMBOL_UNIT, 10.0);
        assert_eq!(200.0 / MILS_PER_SYMBOL_UNIT, 20.0);
        assert_eq!(250.0 / MILS_PER_SYMBOL_UNIT, 25.0);
        assert_eq!(300.0 / MILS_PER_SYMBOL_UNIT, 30.0);
    }
}
