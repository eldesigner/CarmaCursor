use crate::config::Language;

pub struct Strings {
    pub status_disabled: &'static str,
    pub status_fullscreen_paused: &'static str,
    pub status_active: &'static str,
    pub toggle_enabled: &'static str,
    pub toggle_live_3d: &'static str,
    pub toggle_fullscreen: &'static str,
    pub menu_blood_color: &'static str,
    pub color_bright_scarlet: &'static str,
    pub color_scarlet: &'static str,
    pub color_crimson: &'static str,
    pub color_venous: &'static str,
    pub color_zombie_green: &'static str,
    pub menu_intensity: &'static str,
    pub intensity_low: &'static str,
    pub intensity_medium: &'static str,
    pub intensity_high: &'static str,
    pub menu_droplet_size: &'static str,
    pub scale_small: &'static str,
    pub scale_medium: &'static str,
    pub scale_large: &'static str,
    pub menu_hand_size: &'static str,
    pub size_96: &'static str,
    pub size_128: &'static str,
    pub size_160: &'static str,
    pub menu_language: &'static str,
    pub lang_en: &'static str,
    pub lang_ru: &'static str,
    pub wipe_blood: &'static str,
    pub open_custom: &'static str,
    pub exit: &'static str,
}

pub const EN: Strings = Strings {
    status_disabled: "CarmaCursor 3D — Disabled",
    status_fullscreen_paused: "CarmaCursor 3D — Paused (fullscreen)",
    status_active: "CarmaCursor 3D — Active (Direct3D 11)",
    toggle_enabled: "Enabled",
    toggle_live_3d: "Live 3D hand physics (tilt & click)",
    toggle_fullscreen: "Pause in fullscreen apps",
    menu_blood_color: "Blood color",
    color_bright_scarlet: "Bright scarlet",
    color_scarlet: "Scarlet (recommended)",
    color_crimson: "Crimson",
    color_venous: "Dark venous",
    color_zombie_green: "Zombie green (1997)",
    menu_intensity: "Blood intensity",
    intensity_low: "Low",
    intensity_medium: "Medium",
    intensity_high: "High (gore!)",
    menu_droplet_size: "Droplet size",
    scale_small: "Small drops",
    scale_medium: "Medium drops (realistic)",
    scale_large: "Heavy clots",
    menu_hand_size: "3D hand size",
    size_96: "96×96",
    size_128: "128×128 (classic)",
    size_160: "160×160 (giant)",
    menu_language: "Language / Язык",
    lang_en: "English",
    lang_ru: "Русский",
    wipe_blood: "Wipe blood off screen",
    open_custom: "Custom cursor folder...",
    exit: "Exit",
};

pub const RU: Strings = Strings {
    status_disabled: "CarmaCursor 3D — Выключен",
    status_fullscreen_paused: "CarmaCursor 3D — Пауза (полный экран)",
    status_active: "CarmaCursor 3D — Активен (Direct3D 11)",
    toggle_enabled: "Включено",
    toggle_live_3d: "Живая 3D-физика руки (наклон и клик)",
    toggle_fullscreen: "Пауза в полноэкранных играх",
    menu_blood_color: "Цвет крови",
    color_bright_scarlet: "Ярко-алая",
    color_scarlet: "Алая (рекомендуется)",
    color_crimson: "Рубиновая",
    color_venous: "Тёмная венозная",
    color_zombie_green: "Зелёная (зомби 1997)",
    menu_intensity: "Интенсивность крови",
    intensity_low: "Мало",
    intensity_medium: "Средне",
    intensity_high: "Много (мясо!)",
    menu_droplet_size: "Размер капель крови",
    scale_small: "Мелкие капли",
    scale_medium: "Средние капли (реалистично)",
    scale_large: "Крупные сгустки",
    menu_hand_size: "Размер 3D-руки",
    size_96: "96×96",
    size_128: "128×128 (как в игре)",
    size_160: "160×160 (гигантская)",
    menu_language: "Language / Язык",
    lang_en: "English",
    lang_ru: "Русский",
    wipe_blood: "Смыть кровь с экрана",
    open_custom: "Папка для своего курсора...",
    exit: "Выход",
};

pub fn strings(lang: Language) -> &'static Strings {
    match lang {
        Language::En => &EN,
        Language::Ru => &RU,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_locales_are_populated() {
        for s in [strings(Language::En), strings(Language::Ru)] {
            assert!(!s.status_disabled.is_empty());
            assert!(!s.status_fullscreen_paused.is_empty());
            assert!(!s.status_active.is_empty());
            assert!(!s.toggle_enabled.is_empty());
            assert!(!s.toggle_live_3d.is_empty());
            assert!(!s.toggle_fullscreen.is_empty());
            assert!(!s.menu_blood_color.is_empty());
            assert!(!s.color_bright_scarlet.is_empty());
            assert!(!s.color_scarlet.is_empty());
            assert!(!s.color_crimson.is_empty());
            assert!(!s.color_venous.is_empty());
            assert!(!s.color_zombie_green.is_empty());
            assert!(!s.menu_intensity.is_empty());
            assert!(!s.intensity_low.is_empty());
            assert!(!s.intensity_medium.is_empty());
            assert!(!s.intensity_high.is_empty());
            assert!(!s.menu_droplet_size.is_empty());
            assert!(!s.scale_small.is_empty());
            assert!(!s.scale_medium.is_empty());
            assert!(!s.scale_large.is_empty());
            assert!(!s.menu_hand_size.is_empty());
            assert!(!s.size_96.is_empty());
            assert!(!s.size_128.is_empty());
            assert!(!s.size_160.is_empty());
            assert!(!s.menu_language.is_empty());
            assert!(!s.lang_en.is_empty());
            assert!(!s.lang_ru.is_empty());
            assert!(!s.wipe_blood.is_empty());
            assert!(!s.open_custom.is_empty());
            assert!(!s.exit.is_empty());
        }
    }
}
