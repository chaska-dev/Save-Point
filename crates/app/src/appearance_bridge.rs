//! Color scheme, accent and controls color: applies the saved choice at
//! startup and saves each change made in Settings.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use music_core::Config;
use music_core::config::{CoverShape, Language, ThemeMode, format_hex_color, parse_hex_color};
use slint::{Color, ComponentHandle};

use crate::{AccentPresets, AppLanguage, AppScheme, AppWindow, AppearanceState, Theme, i18n};

/// Text/icon colors used on top of a custom controls color.
const DARK_INK: Color = Color::from_rgb_u8(0x14, 0x12, 0x10);
const LIGHT_INK: Color = Color::from_rgb_u8(0xfa, 0xf8, 0xf2);

/// Above this relative luminance a color reads as light (dark ink on it).
const LIGHT_LUMINANCE: f32 = 0.42;

/// Applies the saved appearance and connects the Settings callbacks.
pub fn install(window: &AppWindow, config: Rc<RefCell<Config>>, config_file: PathBuf) {
    apply(window, &config.borrow());
    let state = window.global::<AppearanceState>();
    let language = config.borrow().appearance.language;
    i18n::apply(language);
    state.set_language(app_language(language));
    state.set_round_covers(config.borrow().appearance.cover_shape == CoverShape::Round);

    {
        let weak = window.as_weak();
        let config = config.clone();
        let config_file = config_file.clone();
        state.on_set_language(move |choice| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let language = config_language(choice);
            let mut config = config.borrow_mut();
            if config.appearance.language == language {
                return;
            }
            config.appearance.language = language;
            if let Err(e) = config.save(&config_file) {
                log::warn!("cannot save config: {e}");
            }
            drop(config);
            i18n::apply(language);
            let state = window.global::<AppearanceState>();
            state.set_language(choice);
            state.invoke_language_applied();
        });
    }

    {
        let weak = window.as_weak();
        let config = config.clone();
        let config_file = config_file.clone();
        state.on_set_round_covers(move |round| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let shape = if round {
                CoverShape::Round
            } else {
                CoverShape::Square
            };
            let mut config = config.borrow_mut();
            if config.appearance.cover_shape == shape {
                return;
            }
            config.appearance.cover_shape = shape;
            if let Err(e) = config.save(&config_file) {
                log::warn!("cannot save config: {e}");
            }
            drop(config);
            window.global::<AppearanceState>().set_round_covers(round);
        });
    }

    let change = Rc::new({
        let weak = window.as_weak();
        move |edit: &dyn Fn(&mut Config)| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let mut config = config.borrow_mut();
            edit(&mut config);
            apply(&window, &config);
            if let Err(e) = config.save(&config_file) {
                log::warn!("cannot save config: {e}");
            }
        }
    });

    let c = change.clone();
    state.on_set_scheme(move |scheme| c(&|config| config.appearance.theme = mode(scheme)));

    let c = change.clone();
    state.on_set_accent(move |color| {
        let hex = hex(color);
        c(&|config| config.appearance.accent = Some(hex.clone()));
    });
    let c = change.clone();
    state.on_set_accent_hex(move |text| match parse_hex_color(&text) {
        Some(rgb) => {
            c(&|config| config.appearance.accent = Some(format_hex_color(rgb)));
            true
        }
        None => false,
    });
    let c = change.clone();
    state.on_reset_accent(move || c(&|config| config.appearance.accent = None));

    let c = change.clone();
    state.on_set_controls(move |color| {
        let hex = hex(color);
        c(&|config| config.appearance.controls = Some(hex.clone()));
    });
    let c = change.clone();
    state.on_set_controls_hex(move |text| match parse_hex_color(&text) {
        Some(rgb) => {
            c(&|config| config.appearance.controls = Some(format_hex_color(rgb)));
            true
        }
        None => false,
    });
    let c = change;
    state.on_reset_controls(move || c(&|config| config.appearance.controls = None));
}

/// Pushes the config's appearance into the `Theme` global.
fn apply(window: &AppWindow, config: &Config) {
    let appearance = &config.appearance;
    let theme = window.global::<Theme>();
    let state = window.global::<AppearanceState>();

    theme.set_scheme(scheme(appearance.theme));

    let default_accent = window.global::<AccentPresets>().get_default_accent();
    let accent = appearance
        .accent
        .as_deref()
        .and_then(parse_hex_color)
        .map(rgb_color)
        .unwrap_or(default_accent);
    theme.set_accent(accent);
    state.set_accent_hex(hex(accent).into());

    match appearance.controls.as_deref().and_then(parse_hex_color) {
        Some(rgb) => {
            let color = rgb_color(rgb);
            theme.set_custom_controls(true);
            theme.set_controls(color);
            theme.set_on_controls(ink_on(color));
            state.set_controls_hex(hex(color).into());
        }
        None => {
            theme.set_custom_controls(false);
            // The field stays empty while controls follow the scheme.
            state.set_controls_hex("".into());
        }
    }
}

fn scheme(mode: ThemeMode) -> AppScheme {
    match mode {
        ThemeMode::Default => AppScheme::Indigo,
        ThemeMode::Light => AppScheme::Light,
        ThemeMode::Dark => AppScheme::Dark,
        ThemeMode::Black => AppScheme::Black,
    }
}

fn app_language(language: Language) -> AppLanguage {
    match language {
        Language::Automatic => AppLanguage::Automatic,
        Language::English => AppLanguage::English,
        Language::Spanish => AppLanguage::Spanish,
        Language::Portuguese => AppLanguage::Portuguese,
    }
}

fn config_language(language: AppLanguage) -> Language {
    match language {
        AppLanguage::Automatic => Language::Automatic,
        AppLanguage::English => Language::English,
        AppLanguage::Spanish => Language::Spanish,
        AppLanguage::Portuguese => Language::Portuguese,
    }
}

fn mode(scheme: AppScheme) -> ThemeMode {
    match scheme {
        AppScheme::Indigo => ThemeMode::Default,
        AppScheme::Light => ThemeMode::Light,
        AppScheme::Dark => ThemeMode::Dark,
        AppScheme::Black => ThemeMode::Black,
    }
}

fn rgb_color([r, g, b]: [u8; 3]) -> Color {
    Color::from_rgb_u8(r, g, b)
}

fn hex(color: Color) -> String {
    format_hex_color([color.red(), color.green(), color.blue()])
}

/// Dark or light ink, whichever reads on `background`.
fn ink_on(background: Color) -> Color {
    if relative_luminance(background) > LIGHT_LUMINANCE {
        DARK_INK
    } else {
        LIGHT_INK
    }
}

/// WCAG relative luminance (0 = black, 1 = white).
fn relative_luminance(color: Color) -> f32 {
    let linear = |channel: u8| {
        let c = f32::from(channel) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.red()) + 0.7152 * linear(color.green()) + 0.0722 * linear(color.blue())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ink_contrasts_with_the_controls_color() {
        assert_eq!(ink_on(Color::from_rgb_u8(0xec, 0xe6, 0xd6)), DARK_INK);
        assert_eq!(ink_on(Color::from_rgb_u8(0xf2, 0xc1, 0x4e)), DARK_INK);
        assert_eq!(ink_on(Color::from_rgb_u8(0x30, 0x30, 0x80)), LIGHT_INK);
        assert_eq!(ink_on(Color::from_rgb_u8(0, 0, 0)), LIGHT_INK);
    }

    #[test]
    fn schemes_map_both_ways() {
        for mode_value in [
            ThemeMode::Default,
            ThemeMode::Light,
            ThemeMode::Dark,
            ThemeMode::Black,
        ] {
            assert_eq!(mode(scheme(mode_value)), mode_value);
        }
    }
}
