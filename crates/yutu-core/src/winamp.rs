//! Classic Winamp skins (`.wsz`): a zip of BMP sprite sheets plus a few
//! text files. Two uses:
//!
//! - a theme: `pledit.txt` (playlist colors), `viscolor.txt` and the
//!   main window's average color become a [`crate::theme`] palette
//!   (`skin_theme_toml`), so the whole app takes the skin's colors;
//! - the classic mini player: [`ClassicSkin`] crops the sprites the
//!   275x116 main window is drawn from (the UI paints them).
//!
//! Sprite coordinates follow Webamp's `skinSprites.ts` and
//! `main-window.css` (MIT, github.com/captbaritone/webamp), the
//! reference for the Winamp 2 format. Rules:
//! - Archives are read in memory with caps on size, entry count and
//!   unpacked bytes (a skin is a few hundred KB; a zip bomb is not).
//! - File names match case-insensitively by base name (skins ship
//!   `Main.bmp`, `MAIN.BMP`, or a subfolder).
//! - Only `main.bmp` is required: any other missing sheet leaves those
//!   sprites out (the original base skin is Nullsoft's and cannot
//!   ship, so there is nothing to fall back to).

use crate::theme::{self, Format, Rgba};
use std::collections::HashMap;
use std::io::Read;

/// Largest `.wsz` file accepted (bytes).
pub const MAX_WSZ_BYTES: u64 = 8 * 1024 * 1024;
/// Most entries read from one archive.
pub const MAX_WSZ_ENTRIES: usize = 512;
/// Largest single unpacked entry (bytes).
pub const MAX_ENTRY_BYTES: u64 = 4 * 1024 * 1024;
/// Most unpacked bytes in total.
pub const MAX_UNPACKED_BYTES: u64 = 32 * 1024 * 1024;

/// Classic main window size (pixels at 1x).
pub const MAIN_W: u32 = 275;
pub const MAIN_H: u32 = 116;

/// Why a skin could not be used (shown to users, so plain language).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SkinError {
    #[error("skin file is larger than 8 MB")]
    TooLarge,
    #[error("not a Winamp skin archive: {0}")]
    NotZip(String),
    #[error("the skin unpacks to too much data")]
    Bomb,
    #[error("the skin has no main.bmp")]
    NoMain,
    #[error("could not read the skin: {0}")]
    Io(String),
}

/// A `.wsz` archive's files, keyed by lowercase base name.
#[derive(Debug, Clone, Default)]
pub struct Wsz {
    files: HashMap<String, Vec<u8>>,
}

impl Wsz {
    /// Read an archive from memory (see the module caps).
    pub fn read(bytes: &[u8]) -> Result<Self, SkinError> {
        if bytes.len() as u64 > MAX_WSZ_BYTES {
            return Err(SkinError::TooLarge);
        }
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))
            .map_err(|e| SkinError::NotZip(e.to_string()))?;
        if zip.len() > MAX_WSZ_ENTRIES {
            return Err(SkinError::Bomb);
        }
        let mut files = HashMap::new();
        let mut total = 0u64;
        for i in 0..zip.len() {
            let mut entry = zip
                .by_index(i)
                .map_err(|e| SkinError::NotZip(e.to_string()))?;
            if entry.is_dir() {
                continue;
            }
            let full = entry.name().map(|n| n.to_string()).unwrap_or_default();
            let name = full
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            if name.is_empty() || entry.size() > MAX_ENTRY_BYTES {
                continue;
            }
            // Never trust the header's size: read at most the cap + 1.
            let mut data = Vec::new();
            (&mut entry)
                .take(MAX_ENTRY_BYTES + 1)
                .read_to_end(&mut data)
                .map_err(|e| SkinError::NotZip(e.to_string()))?;
            if data.len() as u64 > MAX_ENTRY_BYTES {
                continue;
            }
            total += data.len() as u64;
            if total > MAX_UNPACKED_BYTES {
                return Err(SkinError::Bomb);
            }
            // First file of a name wins (some skins carry duplicates in
            // a subfolder).
            files.entry(name).or_insert(data);
        }
        Ok(Self { files })
    }

    /// Read a `.wsz` from disk.
    pub fn open(path: &std::path::Path) -> Result<Self, SkinError> {
        let meta = std::fs::metadata(path).map_err(|e| SkinError::Io(e.to_string()))?;
        if meta.len() > MAX_WSZ_BYTES {
            return Err(SkinError::TooLarge);
        }
        let bytes = std::fs::read(path).map_err(|e| SkinError::Io(e.to_string()))?;
        Self::read(&bytes)
    }

    /// Raw bytes of a file (any case).
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.files
            .get(&name.to_ascii_lowercase())
            .map(Vec::as_slice)
    }

    /// A text file, lossy UTF-8 (skins are often Latin-1).
    pub fn text(&self, name: &str) -> Option<String> {
        self.get(name)
            .map(|b| String::from_utf8_lossy(b).into_owned())
    }

    /// Decode a BMP sheet (PNG too: some later skins ship them).
    pub fn image(&self, name: &str) -> Option<image::RgbaImage> {
        let bytes = self.get(name)?;
        image::load_from_memory(bytes).ok().map(|i| i.to_rgba8())
    }
}

/// The sprite sheets of a classic skin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sheet {
    Main,
    Cbuttons,
    Titlebar,
    Posbar,
    Volume,
    Balance,
    Playpaus,
    Shufrep,
    Monoster,
    Numbers,
    NumsEx,
    Text,
    /// Equalizer window.
    Eqmain,
    /// Playlist window (tiles, buttons).
    Pledit,
    /// Equalizer window shade strip.
    EqEx,
}

impl Sheet {
    pub const ALL: [Sheet; 15] = [
        Sheet::Main,
        Sheet::Cbuttons,
        Sheet::Titlebar,
        Sheet::Posbar,
        Sheet::Volume,
        Sheet::Balance,
        Sheet::Playpaus,
        Sheet::Shufrep,
        Sheet::Monoster,
        Sheet::Numbers,
        Sheet::NumsEx,
        Sheet::Text,
        Sheet::Eqmain,
        Sheet::Pledit,
        Sheet::EqEx,
    ];

    /// File name inside the archive.
    pub fn file(self) -> &'static str {
        match self {
            Sheet::Main => "main.bmp",
            Sheet::Cbuttons => "cbuttons.bmp",
            Sheet::Titlebar => "titlebar.bmp",
            Sheet::Posbar => "posbar.bmp",
            Sheet::Volume => "volume.bmp",
            Sheet::Balance => "balance.bmp",
            Sheet::Playpaus => "playpaus.bmp",
            Sheet::Shufrep => "shufrep.bmp",
            Sheet::Monoster => "monoster.bmp",
            Sheet::Numbers => "numbers.bmp",
            Sheet::NumsEx => "nums_ex.bmp",
            Sheet::Text => "text.bmp",
            Sheet::Eqmain => "eqmain.bmp",
            Sheet::Pledit => "pledit.bmp",
            Sheet::EqEx => "eq_ex.bmp",
        }
    }
}

/// A sprite: a rectangle on a sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Sprite {
    pub sheet: Sheet,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

const fn sp(sheet: Sheet, x: u32, y: u32, w: u32, h: u32) -> Sprite {
    Sprite { sheet, x, y, w, h }
}

/// Sprite rectangles (Webamp `skinSprites.ts`).
pub mod sprites {
    use super::{sp, Sheet::*, Sprite};
    pub const MAIN_WINDOW: Sprite = sp(Main, 0, 0, 275, 116);
    pub const TITLE_BAR: Sprite = sp(Titlebar, 27, 15, 275, 14);
    pub const TITLE_BAR_SELECTED: Sprite = sp(Titlebar, 27, 0, 275, 14);
    pub const CLUTTER_BAR: Sprite = sp(Titlebar, 304, 0, 8, 43);
    pub const MINIMIZE_DEPRESSED: Sprite = sp(Titlebar, 9, 9, 9, 9);
    pub const CLOSE_DEPRESSED: Sprite = sp(Titlebar, 18, 9, 9, 9);
    pub const PREVIOUS: Sprite = sp(Cbuttons, 0, 0, 23, 18);
    pub const PREVIOUS_ACTIVE: Sprite = sp(Cbuttons, 0, 18, 23, 18);
    pub const PLAY: Sprite = sp(Cbuttons, 23, 0, 23, 18);
    pub const PLAY_ACTIVE: Sprite = sp(Cbuttons, 23, 18, 23, 18);
    pub const PAUSE: Sprite = sp(Cbuttons, 46, 0, 23, 18);
    pub const PAUSE_ACTIVE: Sprite = sp(Cbuttons, 46, 18, 23, 18);
    pub const STOP: Sprite = sp(Cbuttons, 69, 0, 23, 18);
    pub const STOP_ACTIVE: Sprite = sp(Cbuttons, 69, 18, 23, 18);
    pub const NEXT: Sprite = sp(Cbuttons, 92, 0, 22, 18);
    pub const NEXT_ACTIVE: Sprite = sp(Cbuttons, 92, 18, 22, 18);
    pub const EJECT: Sprite = sp(Cbuttons, 114, 0, 22, 16);
    pub const EJECT_ACTIVE: Sprite = sp(Cbuttons, 114, 16, 22, 16);
    pub const POSITION_BACKGROUND: Sprite = sp(Posbar, 0, 0, 248, 10);
    pub const POSITION_THUMB: Sprite = sp(Posbar, 248, 0, 29, 10);
    pub const POSITION_THUMB_SELECTED: Sprite = sp(Posbar, 278, 0, 29, 10);
    pub const VOLUME_THUMB: Sprite = sp(Volume, 15, 422, 14, 11);
    pub const VOLUME_THUMB_SELECTED: Sprite = sp(Volume, 0, 422, 14, 11);
    pub const BALANCE_THUMB: Sprite = sp(Balance, 15, 422, 14, 11);
    pub const PLAYING: Sprite = sp(Playpaus, 0, 0, 9, 9);
    pub const PAUSED: Sprite = sp(Playpaus, 9, 0, 9, 9);
    pub const STOPPED: Sprite = sp(Playpaus, 18, 0, 9, 9);
    pub const SHUFFLE: Sprite = sp(Shufrep, 28, 0, 47, 15);
    pub const SHUFFLE_DEPRESSED: Sprite = sp(Shufrep, 28, 15, 47, 15);
    pub const SHUFFLE_SELECTED: Sprite = sp(Shufrep, 28, 30, 47, 15);
    pub const SHUFFLE_SELECTED_DEPRESSED: Sprite = sp(Shufrep, 28, 45, 47, 15);
    pub const REPEAT: Sprite = sp(Shufrep, 0, 0, 28, 15);
    pub const REPEAT_DEPRESSED: Sprite = sp(Shufrep, 0, 15, 28, 15);
    pub const REPEAT_SELECTED: Sprite = sp(Shufrep, 0, 30, 28, 15);
    pub const REPEAT_SELECTED_DEPRESSED: Sprite = sp(Shufrep, 0, 45, 28, 15);
    pub const EQ_BUTTON: Sprite = sp(Shufrep, 0, 61, 23, 12);
    pub const PLAYLIST_BUTTON: Sprite = sp(Shufrep, 23, 61, 23, 12);
    pub const STEREO: Sprite = sp(Monoster, 0, 12, 29, 12);
    pub const STEREO_SELECTED: Sprite = sp(Monoster, 0, 0, 29, 12);
    pub const MONO: Sprite = sp(Monoster, 29, 12, 27, 12);
    pub const EQ_BUTTON_SELECTED: Sprite = sp(Shufrep, 0, 73, 23, 12);
    pub const PLAYLIST_BUTTON_SELECTED: Sprite = sp(Shufrep, 23, 73, 23, 12);

    // Equalizer window (eqmain.bmp).
    pub const EQ_WINDOW: Sprite = sp(Eqmain, 0, 0, 275, 116);
    pub const EQ_TITLE_BAR_SELECTED: Sprite = sp(Eqmain, 0, 134, 275, 14);
    pub const EQ_SLIDER_THUMB: Sprite = sp(Eqmain, 0, 164, 11, 11);
    pub const EQ_SLIDER_THUMB_SELECTED: Sprite = sp(Eqmain, 0, 176, 11, 11);
    pub const EQ_CLOSE_ACTIVE: Sprite = sp(Eqmain, 0, 125, 9, 9);
    pub const EQ_ON: Sprite = sp(Eqmain, 10, 119, 26, 12);
    pub const EQ_ON_DEPRESSED: Sprite = sp(Eqmain, 128, 119, 26, 12);
    pub const EQ_ON_SELECTED: Sprite = sp(Eqmain, 69, 119, 26, 12);
    pub const EQ_ON_SELECTED_DEPRESSED: Sprite = sp(Eqmain, 187, 119, 26, 12);
    pub const EQ_AUTO: Sprite = sp(Eqmain, 36, 119, 32, 12);
    pub const EQ_GRAPH_BACKGROUND: Sprite = sp(Eqmain, 0, 294, 113, 19);
    pub const EQ_PRESETS: Sprite = sp(Eqmain, 224, 164, 44, 12);
    pub const EQ_PRESETS_SELECTED: Sprite = sp(Eqmain, 224, 176, 44, 12);
    pub const EQ_PREAMP_LINE: Sprite = sp(Eqmain, 0, 314, 113, 1);

    // Playlist window (pledit.bmp).
    pub const PL_TOP_TILE: Sprite = sp(Pledit, 127, 0, 25, 20);
    pub const PL_TOP_LEFT: Sprite = sp(Pledit, 0, 0, 25, 20);
    pub const PL_TITLE: Sprite = sp(Pledit, 26, 0, 100, 20);
    pub const PL_TOP_RIGHT: Sprite = sp(Pledit, 153, 0, 25, 20);
    pub const PL_LEFT_TILE: Sprite = sp(Pledit, 0, 42, 12, 29);
    pub const PL_RIGHT_TILE: Sprite = sp(Pledit, 31, 42, 20, 29);
    pub const PL_BOTTOM_LEFT: Sprite = sp(Pledit, 0, 72, 125, 38);
    pub const PL_BOTTOM_RIGHT: Sprite = sp(Pledit, 126, 72, 150, 38);
    pub const PL_SCROLL_HANDLE: Sprite = sp(Pledit, 52, 53, 8, 18);
    pub const PL_SCROLL_HANDLE_SELECTED: Sprite = sp(Pledit, 61, 53, 8, 18);
    pub const PL_CLOSE_SELECTED: Sprite = sp(Pledit, 52, 42, 9, 9);
    pub const PL_COLLAPSE_SELECTED: Sprite = sp(Pledit, 62, 42, 9, 9);
    pub const PL_EXPAND_SELECTED: Sprite = sp(Pledit, 150, 42, 9, 9);
    pub const PL_SHADE: Sprite = sp(Pledit, 72, 57, 25, 14);
    pub const PL_SHADE_LEFT: Sprite = sp(Pledit, 72, 42, 25, 14);
    pub const PL_SHADE_RIGHT_SELECTED: Sprite = sp(Pledit, 99, 42, 50, 14);

    // Title bar extras: options and shade buttons, the shade strip,
    // the clutter bar's lit letters.
    pub const OPTIONS_DEPRESSED: Sprite = sp(Titlebar, 0, 9, 9, 9);
    pub const SHADE_DEPRESSED: Sprite = sp(Titlebar, 9, 18, 9, 9);
    pub const MAIN_SHADE: Sprite = sp(Titlebar, 27, 29, 275, 14);
    pub const MAIN_SHADE_BUTTON_DEPRESSED: Sprite = sp(Titlebar, 9, 27, 9, 9);
    pub const MAIN_SHADE_POSITION: Sprite = sp(Titlebar, 0, 36, 17, 7);
    pub const MAIN_SHADE_THUMB: Sprite = sp(Titlebar, 20, 36, 3, 7);
    pub const CLUTTER_O: Sprite = sp(Titlebar, 304, 47, 8, 8);
    pub const CLUTTER_A: Sprite = sp(Titlebar, 312, 55, 8, 7);
    pub const CLUTTER_I: Sprite = sp(Titlebar, 320, 62, 8, 7);
    pub const CLUTTER_D: Sprite = sp(Titlebar, 328, 69, 8, 8);

    // Remaining-time minus sign (numbers.bmp / nums_ex.bmp).
    pub const MINUS: Sprite = sp(Numbers, 20, 6, 5, 1);
    pub const MINUS_EX: Sprite = sp(NumsEx, 99, 0, 9, 13);

    // Equalizer shade strip (eq_ex.bmp).
    pub const EQ_SHADE: Sprite = sp(EqEx, 0, 0, 275, 14);
    pub const EQ_SHADE_MAXIMIZE_ACTIVE: Sprite = sp(EqEx, 1, 38, 9, 9);
    pub const EQ_MINIMIZE_ACTIVE: Sprite = sp(EqEx, 1, 47, 9, 9);
    pub const EQ_SHADE_CLOSE_ACTIVE: Sprite = sp(EqEx, 11, 47, 9, 9);
}

/// Equalizer band slider background frame `i` (0 = -12 dB at the
/// bottom, 27 = +12 dB): 14 frames per row, 15px apart, two rows.
pub fn eq_slider_frame(i: u32) -> Sprite {
    let i = i.min(SLIDER_FRAMES - 1);
    sp(
        Sheet::Eqmain,
        13 + (i % 14) * 15,
        164 + (i / 14) * 65,
        14,
        63,
    )
}

/// Volume / balance backgrounds: 28 frames, 15px apart on the sheet.
pub const SLIDER_FRAMES: u32 = 28;

/// Volume background frame `i` (0 = silent, 27 = full).
pub fn volume_frame(i: u32) -> Sprite {
    sp(Sheet::Volume, 0, i.min(SLIDER_FRAMES - 1) * 15, 68, 13)
}

/// Balance background frame `i` (0 = centered).
pub fn balance_frame(i: u32) -> Sprite {
    sp(Sheet::Balance, 9, i.min(SLIDER_FRAMES - 1) * 15, 38, 13)
}

/// Time digit `d` (0..=9) from `nums_ex.bmp` when present, else
/// `numbers.bmp`.
pub fn digit(d: u8, ex: bool) -> Sprite {
    let sheet = if ex { Sheet::NumsEx } else { Sheet::Numbers };
    sp(sheet, u32::from(d.min(9)) * 9, 0, 9, 13)
}

/// Bitmap font cell size (`text.bmp`).
pub const CHAR_W: u32 = 5;
pub const CHAR_H: u32 = 6;

/// `text.bmp` cell (row, column) for a character (Webamp
/// `FONT_LOOKUP`): letters are case-insensitive, unknowns read as a
/// space.
pub fn font_cell(c: char) -> (u32, u32) {
    let c = c.to_ascii_lowercase();
    match c {
        'a'..='z' => (0, c as u32 - 'a' as u32),
        '"' => (0, 26),
        '@' => (0, 27),
        '0'..='9' => (1, c as u32 - '0' as u32),
        '\u{2026}' => (1, 10),
        '.' => (1, 11),
        ':' => (1, 12),
        '(' => (1, 13),
        ')' => (1, 14),
        '-' => (1, 15),
        '\'' => (1, 16),
        '!' => (1, 17),
        '_' => (1, 18),
        '+' => (1, 19),
        '\\' => (1, 20),
        '/' => (1, 21),
        '[' | '<' | '{' => (1, 22),
        ']' | '>' | '}' => (1, 23),
        '^' => (1, 24),
        '&' => (1, 25),
        '%' => (1, 26),
        ',' => (1, 27),
        '=' => (1, 28),
        '$' => (1, 29),
        '#' => (1, 30),
        '\u{c5}' | '\u{e5}' => (2, 0),
        '\u{d6}' | '\u{f6}' => (2, 1),
        '\u{c4}' | '\u{e4}' => (2, 2),
        '?' => (2, 3),
        '*' => (2, 4),
        _ => (0, 30),
    }
}

/// The sprite of a font character.
pub fn glyph(c: char) -> Sprite {
    let (row, col) = font_cell(c);
    sp(Sheet::Text, col * CHAR_W, row * CHAR_H, CHAR_W, CHAR_H)
}

/// Positions of the main window parts (Webamp `main-window.css`).
pub mod layout {
    /// (x, y, w, h) at 1x.
    pub type Rect = (f32, f32, f32, f32);
    pub const TITLE_BAR: Rect = (0.0, 0.0, 275.0, 14.0);
    /// Every window's height when shaded (a title strip).
    pub const SHADE_H: f32 = 14.0;
    pub const OPTIONS: Rect = (6.0, 3.0, 9.0, 9.0);
    pub const MINIMIZE: Rect = (244.0, 3.0, 9.0, 9.0);
    pub const SHADE: Rect = (254.0, 3.0, 9.0, 9.0);
    pub const CLOSE: Rect = (264.0, 3.0, 9.0, 9.0);
    pub const CLUTTER_BAR: Rect = (10.0, 22.0, 8.0, 43.0);
    /// Clutter bar letters O, A, I, D, V.
    pub const CLUTTER_O: Rect = (10.0, 25.0, 8.0, 8.0);
    pub const CLUTTER_A: Rect = (10.0, 33.0, 8.0, 7.0);
    pub const CLUTTER_I: Rect = (10.0, 40.0, 8.0, 7.0);
    pub const CLUTTER_D: Rect = (10.0, 47.0, 8.0, 8.0);
    /// The time display (click: elapsed / remaining).
    pub const TIME: Rect = (39.0, 26.0, 59.0, 13.0);
    /// Minus sign spot (numbers.bmp: 5x1 at +6; nums_ex.bmp: a digit).
    pub const MINUS_X: f32 = 38.0;
    // Main window shaded (a 275x14 strip).
    pub const SHADE_TRANSPORT: [Rect; 6] = [
        (169.0, 2.0, 7.0, 10.0),
        (176.0, 2.0, 10.0, 10.0),
        (186.0, 2.0, 9.0, 10.0),
        (195.0, 2.0, 9.0, 10.0),
        (204.0, 2.0, 10.0, 10.0),
        (215.0, 2.0, 10.0, 10.0),
    ];
    pub const SHADE_POSITION: Rect = (226.0, 4.0, 17.0, 7.0);
    /// The shaded strip's visualizer box (spectrum analyzer).
    pub const SHADE_VIS: Rect = (79.0, 5.0, 38.0, 5.0);
    /// The main window's visualizer box (spectrum analyzer).
    pub const VIS: Rect = (24.0, 43.0, 76.0, 16.0);
    pub const SHADE_TIME: (f32, f32) = (127.0, 4.0);
    pub const PLAY_PAUSE: Rect = (26.0, 28.0, 9.0, 9.0);
    /// Time digits' left edges (minutes, minutes, seconds, seconds).
    pub const TIME_DIGITS_X: [f32; 4] = [48.0, 60.0, 78.0, 90.0];
    pub const TIME_Y: f32 = 26.0;
    pub const MARQUEE: Rect = (111.0, 27.0, 154.0, 6.0);
    pub const MONO: Rect = (212.0, 41.0, 27.0, 12.0);
    pub const STEREO: Rect = (239.0, 41.0, 29.0, 12.0);
    pub const VOLUME: Rect = (107.0, 57.0, 68.0, 13.0);
    pub const BALANCE: Rect = (177.0, 57.0, 38.0, 13.0);
    pub const EQ_BUTTON: Rect = (219.0, 58.0, 23.0, 12.0);
    pub const PLAYLIST_BUTTON: Rect = (242.0, 58.0, 23.0, 12.0);
    pub const POSITION: Rect = (16.0, 72.0, 248.0, 10.0);
    pub const PREVIOUS: Rect = (16.0, 88.0, 23.0, 18.0);
    pub const PLAY: Rect = (39.0, 88.0, 23.0, 18.0);
    pub const PAUSE: Rect = (62.0, 88.0, 23.0, 18.0);
    pub const STOP: Rect = (85.0, 88.0, 23.0, 18.0);
    pub const NEXT: Rect = (108.0, 88.0, 22.0, 18.0);
    pub const EJECT: Rect = (136.0, 89.0, 22.0, 16.0);
    pub const SHUFFLE: Rect = (164.0, 89.0, 47.0, 15.0);
    pub const REPEAT: Rect = (210.0, 89.0, 28.0, 15.0);
    /// Thumb sizes and travel.
    pub const POSITION_THUMB_W: f32 = 29.0;
    pub const VOLUME_THUMB_W: f32 = 14.0;

    // Equalizer window (Webamp `equalizer-window.css`), relative to
    // the window's top-left.
    pub const EQ_H: f32 = 116.0;
    pub const EQ_TITLE_BAR: Rect = (0.0, 0.0, 275.0, 14.0);
    pub const EQ_CLOSE: Rect = (264.0, 3.0, 9.0, 9.0);
    pub const EQ_SHADE: Rect = (254.0, 3.0, 9.0, 9.0);
    pub const EQ_ON: Rect = (14.0, 18.0, 26.0, 12.0);
    pub const EQ_AUTO: Rect = (40.0, 18.0, 32.0, 12.0);
    pub const EQ_PRESETS: Rect = (217.0, 18.0, 44.0, 12.0);
    pub const EQ_GRAPH: Rect = (86.0, 17.0, 113.0, 19.0);
    pub const EQ_PREAMP: Rect = (21.0, 38.0, 14.0, 63.0);
    /// Band sliders' left edges (60 Hz .. 16 kHz), top 38, 14x63.
    pub const EQ_BANDS_X: [f32; 10] = [
        78.0, 96.0, 114.0, 132.0, 150.0, 168.0, 186.0, 204.0, 222.0, 240.0,
    ];
    pub const EQ_BAND_Y: f32 = 38.0;
    pub const EQ_BAND_W: f32 = 14.0;
    pub const EQ_BAND_H: f32 = 63.0;
    pub const EQ_THUMB: f32 = 11.0;

    // Playlist window (Webamp `playlist-window.css`) at a fixed width.
    pub const PL_TOP_H: f32 = 20.0;
    pub const PL_BOTTOM_H: f32 = 38.0;
    pub const PL_TILE_H: f32 = 29.0;
    /// Middle tiles shown (the window is not resizable here).
    pub const PL_TILES: u32 = 4;
    pub const PL_H: f32 = PL_TOP_H + PL_TILE_H * PL_TILES as f32 + PL_BOTTOM_H;
    pub const PL_CLOSE: Rect = (264.0, 3.0, 9.0, 9.0);
    pub const PL_SHADE: Rect = (254.0, 3.0, 9.0, 9.0);
    /// Shaded playlist: current song text and its time (right edge).
    pub const PL_SHADE_TEXT: (f32, f32) = (5.0, 4.0);
    pub const PL_SHADE_TIME_RIGHT: f32 = 245.0;
    /// Track list box (inside the left and right edge tiles).
    pub const PL_LIST: Rect = (12.0, 20.0, 243.0, PL_TILE_H * PL_TILES as f32);
    pub const PL_ROW_H: f32 = 13.0;
    pub const PL_LIST_PAD: f32 = 3.0;
    /// Scroll handle column (in the right tile).
    pub const PL_SCROLL_X: f32 = 260.0;
    /// Bottom bar menus (from the window's bottom edge).
    pub const PL_ADD: Rect = (14.0, -30.0, 22.0, 18.0);
    pub const PL_REMOVE: Rect = (43.0, -30.0, 22.0, 18.0);
    pub const PL_SELECT: Rect = (72.0, -30.0, 22.0, 18.0);
    pub const PL_MISC: Rect = (101.0, -30.0, 22.0, 18.0);
    /// List menu, from the window's right edge.
    pub const PL_LIST_RIGHT: Rect = (-44.0, -30.0, 22.0, 18.0);
    /// Right corner (150 wide) parts, relative to its left edge.
    pub const PL_RUNNING_TIME: (f32, f32) = (7.0, 10.0);
    pub const PL_MINI_BUTTONS: (f32, f32) = (3.0, 22.0);
    pub const PL_MINI_TIME: (f32, f32) = (66.0, 23.0);
}

/// A cropped sprite, straight RGBA8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// `pledit.txt` colors (playlist editor), Winamp's defaults when absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PleditColors {
    pub normal: Rgba,
    pub current: Rgba,
    pub normal_bg: Rgba,
    pub selected_bg: Rgba,
}

impl Default for PleditColors {
    fn default() -> Self {
        Self {
            normal: Rgba::rgb(0x00, 0xFF, 0x00),
            current: Rgba::rgb(0xFF, 0xFF, 0xFF),
            normal_bg: Rgba::rgb(0x00, 0x00, 0x00),
            selected_bg: Rgba::rgb(0x00, 0x00, 0xC6),
        }
    }
}

/// Parse `pledit.txt` (INI, `[Text]` keys `Normal`, `Current`,
/// `NormalBG`, `SelectedBG`); missing keys keep the defaults.
pub fn parse_pledit(text: &str) -> PleditColors {
    let mut c = PleditColors::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let Some(color) = Rgba::parse(value.trim().trim_end_matches(';')) else {
            continue;
        };
        match key.trim().to_ascii_lowercase().as_str() {
            "normal" => c.normal = color,
            "current" => c.current = color,
            "normalbg" => c.normal_bg = color,
            "selectedbg" => c.selected_bg = color,
            _ => {}
        }
    }
    c
}

/// Parse `viscolor.txt`: up to 24 `r,g,b` lines (comments after).
pub fn parse_viscolor(text: &str) -> Vec<Rgba> {
    text.lines()
        .filter_map(|line| {
            let nums: Vec<u8> = line
                .split(|c: char| !c.is_ascii_digit())
                .filter(|s| !s.is_empty())
                .take(3)
                .filter_map(|s| s.parse::<u16>().ok().map(|v| v.min(255) as u8))
                .collect();
            (nums.len() == 3).then(|| Rgba::rgb(nums[0], nums[1], nums[2]))
        })
        .take(24)
        .collect()
}

/// Parse the `[Normal]` section of `region.txt` into polygons (window
/// shape). `None` when absent or malformed (the window stays a
/// rectangle).
pub fn parse_region(text: &str) -> Option<Vec<Vec<(f32, f32)>>> {
    let mut in_normal = false;
    let mut counts: Vec<usize> = Vec::new();
    let mut points: Vec<f32> = Vec::new();
    let nums = |s: &str| -> Vec<f32> {
        s.split(|c: char| c == ',' || c.is_whitespace())
            .filter_map(|v| v.trim().parse::<f32>().ok())
            .collect()
    };
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_normal = line.eq_ignore_ascii_case("[normal]");
            continue;
        }
        if !in_normal {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim().to_ascii_lowercase().as_str() {
            "numpoints" => counts = nums(value).into_iter().map(|v| v as usize).collect(),
            "pointlist" => points.extend(nums(value)),
            _ => {}
        }
    }
    let needed: usize = counts.iter().sum::<usize>() * 2;
    if counts.is_empty() || needed == 0 || points.len() < needed {
        return None;
    }
    let mut polys = Vec::new();
    let mut at = 0;
    for n in counts {
        if n < 3 {
            at += n * 2;
            continue;
        }
        polys.push(
            (0..n)
                .map(|i| (points[at + 2 * i], points[at + 2 * i + 1]))
                .collect(),
        );
        at += n * 2;
    }
    (!polys.is_empty()).then_some(polys)
}

/// Which pixels of a `w` x `h` window lie inside the region (pixel
/// centers, even-odd per polygon, union across polygons).
pub fn region_mask(polys: &[Vec<(f32, f32)>], w: u32, h: u32) -> Vec<bool> {
    let inside = |poly: &[(f32, f32)], x: f32, y: f32| {
        let mut odd = false;
        let mut j = poly.len() - 1;
        for i in 0..poly.len() {
            let (xi, yi) = poly[i];
            let (xj, yj) = poly[j];
            if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
                odd = !odd;
            }
            j = i;
        }
        odd
    };
    let mut mask = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            mask.push(polys.iter().any(|p| inside(p, px, py)));
        }
    }
    mask
}

/// A decoded classic skin.
#[derive(Debug, Clone)]
pub struct ClassicSkin {
    sheets: HashMap<Sheet, image::RgbaImage>,
    pub pledit: PleditColors,
    pub viscolor: Vec<Rgba>,
    pub region: Option<Vec<Vec<(f32, f32)>>>,
}

impl ClassicSkin {
    /// Decode every known sheet; `main.bmp` is required.
    pub fn from_wsz(wsz: &Wsz) -> Result<Self, SkinError> {
        let mut sheets = HashMap::new();
        for sheet in Sheet::ALL {
            if let Some(img) = wsz.image(sheet.file()) {
                sheets.insert(sheet, img);
            }
        }
        if !sheets.contains_key(&Sheet::Main) {
            return Err(SkinError::NoMain);
        }
        Ok(Self {
            sheets,
            pledit: wsz
                .text("pledit.txt")
                .map(|t| parse_pledit(&t))
                .unwrap_or_default(),
            viscolor: wsz
                .text("viscolor.txt")
                .map(|t| parse_viscolor(&t))
                .unwrap_or_default(),
            region: wsz.text("region.txt").and_then(|t| parse_region(&t)),
        })
    }

    /// Read and decode a `.wsz` file.
    pub fn open(path: &std::path::Path) -> Result<Self, SkinError> {
        Self::from_wsz(&Wsz::open(path)?)
    }

    pub fn has(&self, sheet: Sheet) -> bool {
        self.sheets.contains_key(&sheet)
    }

    /// Crop a sprite; `None` when its sheet is missing or too small.
    pub fn sprite(&self, s: Sprite) -> Option<Bitmap> {
        let img = self.sheets.get(&s.sheet)?;
        if s.x + s.w > img.width() || s.y + s.h > img.height() || s.w == 0 || s.h == 0 {
            return None;
        }
        let view = image::imageops::crop_imm(img, s.x, s.y, s.w, s.h).to_image();
        Some(Bitmap {
            width: s.w,
            height: s.h,
            rgba: view.into_raw(),
        })
    }

    /// Average color of the main window (the skin's chrome).
    pub fn main_tone(&self) -> Rgba {
        let img = &self.sheets[&Sheet::Main];
        let (mut r, mut g, mut b, mut n) = (0u64, 0u64, 0u64, 0u64);
        for p in img.pixels() {
            r += u64::from(p[0]);
            g += u64::from(p[1]);
            b += u64::from(p[2]);
            n += 1;
        }
        let n = n.max(1);
        Rgba::rgb((r / n) as u8, (g / n) as u8, (b / n) as u8)
    }

    /// The equalizer graph's line colors, top to bottom (19 pixels of
    /// `eqmain.bmp` at 115,294). Empty without the sheet.
    pub fn eq_line_colors(&self) -> Vec<Rgba> {
        let Some(img) = self.sheets.get(&Sheet::Eqmain) else {
            return Vec::new();
        };
        (294..313)
            .filter(|y| 115 < img.width() && *y < img.height())
            .map(|y| {
                let p = img.get_pixel(115, y);
                Rgba::rgb(p[0], p[1], p[2])
            })
            .collect()
    }

    /// The window shape as a 275x116 mask, when the skin has one.
    pub fn mask(&self) -> Option<Vec<bool>> {
        self.region
            .as_ref()
            .map(|polys| region_mask(polys, MAIN_W, MAIN_H))
    }
}

/// A theme file (TOML) for a skin: playlist colors become the app's
/// surfaces and text, the main window's tone the window and panels,
/// the most vivid playlist/visualizer color the accent. The colors are
/// resolved through the theme rules first (derivation and contrast),
/// so the written file is already readable and loads warning-free.
pub fn skin_theme_toml(skin: &ClassicSkin, name: &str, skin_file: &str) -> String {
    let p = skin.pledit;
    let base = if p.normal_bg.luminance() < 0.4 {
        theme::Base::Dark
    } else {
        theme::Base::Light
    };
    let tone = skin.main_tone();
    let (window, panel) = match base {
        theme::Base::Dark => (tone.mix(Rgba::BLACK, 0.55), tone.mix(Rgba::BLACK, 0.4)),
        theme::Base::Light => (tone.mix(Rgba::WHITE, 0.6), tone.mix(Rgba::WHITE, 0.75)),
    };
    let accent = std::iter::once(p.current)
        .chain(skin.viscolor.iter().skip(2).take(16).copied())
        .chain(std::iter::once(p.selected_bg))
        .filter(|c| c.saturation_value().1 >= 0.4)
        .max_by(|a, b| {
            let (sa, va) = a.saturation_value();
            let (sb, vb) = b.saturation_value();
            (sa * va).total_cmp(&(sb * vb))
        })
        .unwrap_or(p.current);
    let keys = [
        ("window", window),
        ("panel", panel),
        ("surface", p.normal_bg),
        ("surface_active", p.selected_bg),
        ("text", p.normal),
        ("accent", accent),
    ];
    let draft = |keys: &[(&str, Rgba)]| {
        let mut out = format!(
            "# Generated from the Winamp skin {skin_file}: edit freely.\nname = \"{}\"\nbase = \"{}\"\nskin = \"{skin_file}\"\n\n[colors]\n",
            name.replace('"', "'"),
            base.key()
        );
        for (k, v) in keys {
            out.push_str(&format!("{k} = \"{}\"\n", v.to_hex()));
        }
        out
    };
    // Resolve once, then write the resolved values of the same keys.
    let resolved = theme::parse("skin", &draft(&keys), Format::Toml)
        .map(|t| t.palette)
        .ok();
    let keys: Vec<(&str, Rgba)> = keys
        .iter()
        .map(|(k, v)| (*k, resolved.and_then(|p| p.get(k)).unwrap_or(*v)))
        .collect();
    draft(&keys)
}

/// A display name from a skin file stem (`base-2.91` -> `Base 2.91`).
pub fn skin_name(stem: &str) -> String {
    let words: Vec<String> = stem
        .split(['_', '-', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect(),
                None => String::new(),
            }
        })
        .collect();
    if words.is_empty() {
        "Winamp skin".into()
    } else {
        words.join(" ")
    }
}

/// A synthetic skin for tests (no third-party art): every sheet at
/// its real size, each sprite cell a flat color with a 1px darker
/// border, so placement shows in screenshots. `pledit.txt` and
/// `viscolor.txt` included.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn fixture_wsz() -> Vec<u8> {
    use std::io::Write;
    let sheet = |w: u32, h: u32, rgb: [u8; 3], cell: (u32, u32)| {
        let img = image::RgbImage::from_fn(w, h, |x, y| {
            let edge = x % cell.0 == 0 || y % cell.1 == 0;
            if edge {
                image::Rgb([rgb[0] / 2, rgb[1] / 2, rgb[2] / 2])
            } else {
                image::Rgb(rgb)
            }
        });
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Bmp)
            .expect("bmp");
        out.into_inner()
    };
    let files: Vec<(&str, Vec<u8>)> = vec![
        ("Fixture/main.bmp", sheet(275, 116, [0x2A, 0x2E, 0x48], (275, 116))),
        ("Fixture/cbuttons.bmp", sheet(136, 36, [0x9A, 0x9A, 0xB0], (23, 18))),
        ("Fixture/titlebar.bmp", sheet(344, 87, [0x3C, 0x50, 0x9C], (9, 9))),
        ("Fixture/posbar.bmp", sheet(307, 10, [0x50, 0x60, 0x50], (248, 10))),
        ("Fixture/volume.bmp", sheet(68, 433, [0x20, 0xA0, 0x40], (68, 15))),
        ("Fixture/balance.bmp", sheet(47, 433, [0x20, 0x80, 0xA0], (38, 15))),
        ("Fixture/playpaus.bmp", sheet(42, 9, [0x00, 0xE0, 0x00], (9, 9))),
        ("Fixture/shufrep.bmp", sheet(92, 85, [0xB0, 0x90, 0x40], (28, 15))),
        ("Fixture/monoster.bmp", sheet(58, 24, [0x60, 0x60, 0x60], (29, 12))),
        ("Fixture/nums_ex.bmp", sheet(108, 13, [0x00, 0xD0, 0x00], (9, 13))),
        ("Fixture/text.bmp", sheet(155, 18, [0x00, 0xE0, 0x00], (5, 6))),
        ("Fixture/eqmain.bmp", sheet(275, 315, [0x34, 0x40, 0x70], (15, 65))),
        ("Fixture/pledit.bmp", sheet(280, 186, [0x30, 0x48, 0x88], (25, 20))),
        ("Fixture/eq_ex.bmp", sheet(275, 56, [0x40, 0x48, 0x78], (275, 14))),
        (
            "Fixture/pledit.txt",
            b"[Text]\r\nNormal=#00FF00\r\nCurrent=#FFFFFF\r\nNormalBG=#000000\r\nSelectedBG=#0000C6\r\n"
                .to_vec(),
        ),
        (
            "Fixture/viscolor.txt",
            b"0,0,0, // background\n24,33,41, // dots\n239,49,16, // top\n".to_vec(),
        ),
    ];
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in &files {
            zip.start_file(*name, opts).expect("zip entry");
            zip.write_all(data).expect("zip write");
        }
        zip.finish().expect("zip finish");
    }
    out.into_inner()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// A BMP of one color.
    fn bmp(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(w, h, image::Rgb(rgb));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Bmp).unwrap();
        out.into_inner()
    }

    /// A small synthetic skin (no third-party art): `files` as given,
    /// zipped with deflate.
    pub(crate) fn wsz(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut out);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (name, data) in files {
                zip.start_file(*name, opts).unwrap();
                zip.write_all(data).unwrap();
            }
            zip.finish().unwrap();
        }
        out.into_inner()
    }

    pub(crate) fn sample_skin() -> Vec<u8> {
        wsz(&[
            ("MySkin/Main.BMP", bmp(275, 116, [0x30, 0x34, 0x50])),
            ("MySkin/cbuttons.bmp", bmp(136, 36, [0x80, 0x80, 0x90])),
            ("MySkin/TITLEBAR.bmp", bmp(344, 87, [0x40, 0x40, 0x60])),
            ("MySkin/posbar.bmp", bmp(307, 10, [0x20, 0x20, 0x20])),
            (
                "MySkin/pledit.txt",
                b"[Text]\r\nNormal=#00FF00\r\nCurrent=#FFFFFF\r\nNormalBG=#000000\r\nSelectedBG=#0000C6\r\nFont=Arial\r\n"
                    .to_vec(),
            ),
            (
                "MySkin/viscolor.txt",
                b"0,0,0, // background\n24,33,41, // dots\n239,49,16, // top\n".to_vec(),
            ),
        ])
    }

    #[test]
    fn reads_archives_case_insensitively_from_subfolders() {
        let w = Wsz::read(&sample_skin()).unwrap();
        assert!(w.get("main.bmp").is_some());
        assert!(w.get("TitleBar.BMP").is_some());
        let skin = ClassicSkin::from_wsz(&w).unwrap();
        assert!(skin.has(Sheet::Cbuttons));
        assert!(!skin.has(Sheet::Volume));
        assert_eq!(skin.pledit.normal, Rgba::rgb(0, 0xFF, 0));
        assert_eq!(skin.viscolor.len(), 3);
        assert_eq!(skin.viscolor[2], Rgba::rgb(239, 49, 16));
    }

    #[test]
    fn rejects_non_skins_and_missing_main() {
        assert!(matches!(Wsz::read(b"not a zip"), Err(SkinError::NotZip(_))));
        let no_main = wsz(&[("pledit.txt", b"[Text]".to_vec())]);
        assert_eq!(
            ClassicSkin::from_wsz(&Wsz::read(&no_main).unwrap()).unwrap_err(),
            SkinError::NoMain
        );
        let huge = vec![0u8; (MAX_WSZ_BYTES + 1) as usize];
        assert_eq!(Wsz::read(&huge).unwrap_err(), SkinError::TooLarge);
    }

    #[test]
    fn oversized_entries_are_skipped() {
        let big = vec![0u8; (MAX_ENTRY_BYTES + 10) as usize];
        let w = Wsz::read(&wsz(&[
            ("main.bmp", bmp(275, 116, [1, 2, 3])),
            ("big.bin", big),
        ]))
        .unwrap();
        assert!(w.get("big.bin").is_none());
        assert!(w.get("main.bmp").is_some());
    }

    #[test]
    fn sprites_crop_and_missing_sheets_are_none() {
        let skin = ClassicSkin::from_wsz(&Wsz::read(&sample_skin()).unwrap()).unwrap();
        let main = skin.sprite(sprites::MAIN_WINDOW).unwrap();
        assert_eq!((main.width, main.height), (275, 116));
        assert_eq!(&main.rgba[..4], &[0x30, 0x34, 0x50, 0xFF]);
        assert!(skin.sprite(sprites::PLAY_ACTIVE).is_some());
        assert!(skin.sprite(volume_frame(27)).is_none(), "no volume.bmp");
        // Out of the sheet's bounds: None, never a panic.
        assert!(skin.sprite(sp(Sheet::Cbuttons, 130, 30, 23, 18)).is_none());
    }

    #[test]
    fn font_and_digits_map_like_webamp() {
        assert_eq!(font_cell('A'), (0, 0));
        assert_eq!(font_cell('z'), (0, 25));
        assert_eq!(font_cell('7'), (1, 7));
        assert_eq!(font_cell('-'), (1, 15));
        assert_eq!(font_cell('\u{3042}'), (0, 30), "unknown is a space");
        assert_eq!(glyph('b'), sp(Sheet::Text, 5, 0, 5, 6));
        assert_eq!(digit(3, true), sp(Sheet::NumsEx, 27, 0, 9, 13));
        assert_eq!(volume_frame(99).y, 27 * 15);
    }

    #[test]
    fn pledit_viscolor_and_region_parse() {
        let p = parse_pledit("[Text]\nNormal = #112233\nCurrent=#abcdef\nbogus\n");
        assert_eq!(p.normal, Rgba::rgb(0x11, 0x22, 0x33));
        assert_eq!(p.current, Rgba::rgb(0xAB, 0xCD, 0xEF));
        assert_eq!(p.normal_bg, PleditColors::default().normal_bg);
        let v = parse_viscolor("1,2,3 // a\n\n300, 5, 6\nnope\n");
        assert_eq!(v, vec![Rgba::rgb(1, 2, 3), Rgba::rgb(255, 5, 6)]);
        let r = parse_region(
            "[Normal]\nNumPoints=4,4\nPointList=0,0, 275,0, 275,14, 0,14,   0,20, 275,20, 275,116, 0,116\n[WindowShade]\nNumPoints=4\n",
        )
        .unwrap();
        assert_eq!(r.len(), 2);
        let mask = region_mask(&r, MAIN_W, MAIN_H);
        assert!(mask[(5 * MAIN_W + 10) as usize], "title bar inside");
        assert!(!mask[(16 * MAIN_W + 10) as usize], "gap row cut out");
        assert!(mask[(50 * MAIN_W + 100) as usize]);
        assert_eq!(parse_region("[Normal]\nNumPoints=4\nPointList=0,0\n"), None);
        assert_eq!(parse_region(""), None);
    }

    #[test]
    fn skin_theme_is_readable_and_loads_clean() {
        let skin = ClassicSkin::from_wsz(&Wsz::read(&sample_skin()).unwrap()).unwrap();
        let toml = skin_theme_toml(&skin, "My \"Skin\"", "my-skin.wsz");
        assert!(toml.contains("skin = \"my-skin.wsz\""));
        let t = theme::parse("my-skin", &toml, Format::Toml).unwrap();
        assert!(t.warnings.is_empty(), "{:?}", t.warnings);
        assert_eq!(t.base, theme::Base::Dark);
        assert_eq!(t.skin.as_deref(), Some("my-skin.wsz"));
        // Classic green playlist text stays green (it reads on black).
        assert_eq!(t.palette.text, Rgba::rgb(0, 0xFF, 0));
        // The vivid visualizer orange wins the accent over white.
        assert_eq!(t.palette.accent, Rgba::rgb(239, 49, 16));
    }

    #[test]
    fn fixture_skin_has_every_sprite() {
        let skin = ClassicSkin::from_wsz(&Wsz::read(&fixture_wsz()).unwrap()).unwrap();
        for s in [
            sprites::MAIN_WINDOW,
            sprites::TITLE_BAR_SELECTED,
            sprites::CLUTTER_BAR,
            sprites::NEXT_ACTIVE,
            sprites::EJECT_ACTIVE,
            sprites::POSITION_THUMB_SELECTED,
            sprites::VOLUME_THUMB_SELECTED,
            sprites::BALANCE_THUMB,
            sprites::STOPPED,
            sprites::SHUFFLE_SELECTED_DEPRESSED,
            sprites::PLAYLIST_BUTTON,
            sprites::MONO,
            volume_frame(27),
            balance_frame(27),
            digit(9, true),
            glyph('*'),
            sprites::EQ_WINDOW,
            sprites::EQ_PREAMP_LINE,
            sprites::EQ_PRESETS_SELECTED,
            eq_slider_frame(27),
            sprites::PL_BOTTOM_RIGHT,
            sprites::PL_SCROLL_HANDLE_SELECTED,
        ] {
            assert!(skin.sprite(s).is_some(), "{s:?}");
        }
        assert_eq!(skin.eq_line_colors().len(), 19);
        assert_eq!(eq_slider_frame(0), sp(Sheet::Eqmain, 13, 164, 14, 63));
        assert_eq!(eq_slider_frame(14), sp(Sheet::Eqmain, 13, 229, 14, 63));
        assert_eq!(eq_slider_frame(27), sp(Sheet::Eqmain, 208, 229, 14, 63));
    }

    #[test]
    fn skin_names_read_nicely() {
        assert_eq!(skin_name("base-2.91"), "Base 2.91");
        assert_eq!(skin_name("my_cool skin"), "My Cool Skin");
        assert_eq!(skin_name("--"), "Winamp skin");
    }
}
