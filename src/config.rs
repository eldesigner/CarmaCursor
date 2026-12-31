use std::fs;
use std::path::PathBuf;

use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    En,
    Ru,
}

impl Language {
    pub fn detect_system() -> Self {
        let lang_id = unsafe { GetUserDefaultUILanguage() };
        if (lang_id & 0x3FF) == 0x19 {
            Language::Ru
        } else {
            Language::En
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Language::En => "en",
            Language::Ru => "ru",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "en" | "english" => Some(Language::En),
            "ru" | "russian" => Some(Language::Ru),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intensity {
    Low,
    Medium,
    High,
}

impl Intensity {
    pub fn as_str(self) -> &'static str {
        match self {
            Intensity::Low => "low",
            Intensity::Medium => "medium",
            Intensity::High => "high",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" => Some(Intensity::Low),
            "medium" => Some(Intensity::Medium),
            "high" => Some(Intensity::High),
            _ => None,
        }
    }

    pub fn multiplier(self) -> f32 {
        match self {
            Intensity::Low => 0.55,
            Intensity::Medium => 1.0,
            Intensity::High => 1.8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BloodColor {
    BrightScarlet,
    Scarlet,
    Crimson,
    Venous,
    ZombieGreen,
}

impl BloodColor {
    pub fn as_str(self) -> &'static str {
        match self {
            BloodColor::BrightScarlet => "bright_scarlet",
            BloodColor::Scarlet => "scarlet",
            BloodColor::Crimson => "crimson",
            BloodColor::Venous => "venous",
            BloodColor::ZombieGreen => "zombie_green",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "bright_scarlet" => Some(BloodColor::BrightScarlet),
            "scarlet" => Some(BloodColor::Scarlet),
            "crimson" => Some(BloodColor::Crimson),
            "venous" => Some(BloodColor::Venous),
            "zombie_green" => Some(BloodColor::ZombieGreen),
            _ => None,
        }
    }

    /// Returns `(bright_fresh_rgb, deep_thick_rgb)` in perceptual sRGB [0..1] space.
    pub fn rgb_pair(self) -> ([f32; 3], [f32; 3]) {
        match self {
            BloodColor::BrightScarlet => ([1.00, 0.16, 0.17], [0.74, 0.045, 0.055]),
            BloodColor::Scarlet => ([0.95, 0.085, 0.095], [0.55, 0.022, 0.032]),
            BloodColor::Crimson => ([0.82, 0.045, 0.060], [0.35, 0.012, 0.020]),
            BloodColor::Venous => ([0.56, 0.020, 0.028], [0.16, 0.005, 0.009]),
            BloodColor::ZombieGreen => ([0.20, 0.94, 0.28], [0.05, 0.46, 0.11]),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub enabled: bool,
    pub live_3d_hand: bool,
    pub pause_fullscreen: bool,
    pub language: Language,
    pub blood_color: BloodColor,
    pub intensity: Intensity,
    pub pixel_scale: u32, // 1 = fine droplets, 2 = realistic medium, 3 = heavy globs
    pub cursor_size: u32, // 96, 128, 160
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            live_3d_hand: true,
            pause_fullscreen: true,
            language: Language::detect_system(),
            blood_color: BloodColor::Scarlet,
            intensity: Intensity::Medium,
            pixel_scale: 2,
            cursor_size: 128,
        }
    }
}

impl Config {
    pub fn droplet_scale(&self) -> f32 {
        match self.pixel_scale {
            1 => 0.75,
            2 => 1.0,
            _ => 1.35,
        }
    }

    pub fn path() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|dir| dir.join("carma_cursor.ini")))
            .unwrap_or_else(|| PathBuf::from("carma_cursor.ini"))
    }

    pub fn load() -> Self {
        let path = Self::path();
        match fs::read_to_string(path) {
            Ok(content) => Self::parse(&content),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        let path = Self::path();
        let _ = fs::write(path, self.serialize());
    }

    pub fn serialize(&self) -> String {
        format!(
            "[CarmaCursor]\nenabled={}\nlive_3d_hand={}\npause_fullscreen={}\nlanguage={}\nblood_color={}\nintensity={}\npixel_scale={}\ncursor_size={}\n",
            self.enabled,
            self.live_3d_hand,
            self.pause_fullscreen,
            self.language.as_str(),
            self.blood_color.as_str(),
            self.intensity.as_str(),
            self.pixel_scale,
            self.cursor_size,
        )
    }

    pub fn parse(content: &str) -> Self {
        let mut cfg = Self::default();
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') || line.starts_with('[') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let value = value.trim();
            match key {
                "enabled" => {
                    if let Some(v) = parse_bool(value) {
                        cfg.enabled = v;
                    }
                }
                "live_3d_hand" => {
                    if let Some(v) = parse_bool(value) {
                        cfg.live_3d_hand = v;
                    }
                }
                "pause_fullscreen" => {
                    if let Some(v) = parse_bool(value) {
                        cfg.pause_fullscreen = v;
                    }
                }
                "language" => {
                    if let Some(v) = Language::from_str(value) {
                        cfg.language = v;
                    }
                }
                "blood_color" => {
                    if let Some(v) = BloodColor::from_str(value) {
                        cfg.blood_color = v;
                    }
                }
                "intensity" => {
                    if let Some(v) = Intensity::from_str(value) {
                        cfg.intensity = v;
                    }
                }
                "pixel_scale" | "blood_scale" => {
                    if let Ok(v) = value.parse::<u32>() {
                        if matches!(v, 1 | 2 | 3) {
                            cfg.pixel_scale = v;
                        }
                    }
                }
                "cursor_size" => {
                    if let Ok(v) = value.parse::<u32>() {
                        if matches!(v, 96 | 128 | 160) {
                            cfg.cursor_size = v;
                        }
                    }
                }
                _ => {}
            }
        }
        cfg
    }
}

fn parse_bool(s: &str) -> Option<bool> {
    match s.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_config() {
        for lang in [Language::En, Language::Ru] {
            let cfg = Config {
                enabled: false,
                live_3d_hand: false,
                pause_fullscreen: false,
                language: lang,
                blood_color: BloodColor::ZombieGreen,
                intensity: Intensity::High,
                pixel_scale: 3,
                cursor_size: 160,
            };
            let serialized = cfg.serialize();
            let parsed = Config::parse(&serialized);
            assert_eq!(parsed, cfg);
        }
    }

    #[test]
    fn invalid_or_legacy_values_upgrade_to_defaults() {
        let parsed = Config::parse(
            "intensity=ultra\nlanguage=de\nblood_color=purple\npixel_scale=9\ncursor_size=48\nenabled=maybe\n",
        );
        assert_eq!(parsed, Config::default());
    }
}
