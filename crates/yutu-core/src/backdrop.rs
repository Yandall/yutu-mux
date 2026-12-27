//! Windows 11 system backdrop behind the main window.
//!
//! Pure data (the pref and the `ctl` argument): applying it to a window
//! lives in `yutu-desktop` (`windows_window`), and the see-through
//! window layers in `yutu-ui`. Other platforms keep the setting hidden.

/// Which material Windows draws behind the main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowBackdrop {
    /// Plain theme window color (the default).
    #[default]
    Off,
    /// Wallpaper-tinted, calm (`DWMSBT_MAINWINDOW`).
    Mica,
    /// Mica with a stronger tint (`DWMSBT_TABBEDWINDOW`).
    MicaAlt,
    /// Frosted glass over what is behind the window
    /// (`DWMSBT_TRANSIENTWINDOW`).
    Acrylic,
}

impl WindowBackdrop {
    /// Every pick, in menu order.
    pub const ALL: [WindowBackdrop; 4] = [Self::Off, Self::Mica, Self::MicaAlt, Self::Acrylic];

    /// Stored pref value and `ctl` spelling.
    pub fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Mica => "mica",
            Self::MicaAlt => "mica-alt",
            Self::Acrylic => "acrylic",
        }
    }

    /// Parse a pref value or `ctl` word (case and `_`/space folded);
    /// `None` when unknown.
    pub fn parse(raw: &str) -> Option<Self> {
        let folded: String = raw
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|c| !matches!(c, '-' | '_' | ' '))
            .collect();
        match folded.as_str() {
            "off" | "none" => Some(Self::Off),
            "mica" => Some(Self::Mica),
            "micaalt" | "tabbed" => Some(Self::MicaAlt),
            "acrylic" => Some(Self::Acrylic),
            _ => None,
        }
    }

    /// Product name shown in Settings (Microsoft's names, never
    /// translated); `Off` has no name here, the UI labels it.
    pub fn name(self) -> Option<&'static str> {
        match self {
            Self::Off => None,
            Self::Mica => Some("Mica"),
            Self::MicaAlt => Some("Mica Alt"),
            Self::Acrylic => Some("Acrylic"),
        }
    }

    /// `DWMWA_SYSTEMBACKDROP_TYPE` value: `DWMSBT_NONE` (1) for `Off`,
    /// so turning it off at runtime clears a backdrop set earlier.
    pub fn dwm_value(self) -> i32 {
        match self {
            Self::Off => 1,
            Self::Mica => 2,
            Self::Acrylic => 3,
            Self::MicaAlt => 4,
        }
    }

    pub fn is_on(self) -> bool {
        self != Self::Off
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_and_aliases_parse() {
        for b in WindowBackdrop::ALL {
            assert_eq!(WindowBackdrop::parse(b.key()), Some(b));
        }
        assert_eq!(
            WindowBackdrop::parse("Mica_Alt"),
            Some(WindowBackdrop::MicaAlt)
        );
        assert_eq!(
            WindowBackdrop::parse(" ACRYLIC "),
            Some(WindowBackdrop::Acrylic)
        );
        assert_eq!(WindowBackdrop::parse("blur"), None);
        assert_eq!(WindowBackdrop::default(), WindowBackdrop::Off);
    }

    #[test]
    fn dwm_values_match_the_windows_sdk() {
        // DWM_SYSTEMBACKDROP_TYPE: NONE 1, MAINWINDOW 2,
        // TRANSIENTWINDOW 3, TABBEDWINDOW 4.
        assert_eq!(WindowBackdrop::Off.dwm_value(), 1);
        assert_eq!(WindowBackdrop::Mica.dwm_value(), 2);
        assert_eq!(WindowBackdrop::Acrylic.dwm_value(), 3);
        assert_eq!(WindowBackdrop::MicaAlt.dwm_value(), 4);
    }
}
