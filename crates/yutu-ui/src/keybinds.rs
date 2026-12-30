//! Keyboard shortcuts: the actions a key can run, the chords bound to
//! them (two per action) and the Settings section that rebinds them.
//!
//! Keys reach the app only when no widget took them (a focused text
//! field keeps its typing). [`AppState::on_key`] resolves a press: a
//! shortcut being recorded in Settings takes it first, then the fixed
//! keys (Esc, the Browser Back/Forward keys mouse drivers send), then
//! the [`Keymap`]. The map is saved as the `keybinds` pref, holding
//! only the actions that differ from the defaults.

#[allow(unused_imports)]
use super::*;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use yutu_core::LibraryStore;

/// Chords per action (a primary and an alternative).
pub(crate) const SLOTS: usize = 2;
/// Seek step of the seek shortcuts, in seconds (the seek bar's arrows).
pub(crate) const SEEK_STEP_SECS: f32 = 5.0;
/// Interface scale step of the scale shortcuts (the slider's step).
pub(crate) const SCALE_STEP: f32 = 0.05;
/// Volume step of the volume shortcuts.
pub(crate) const VOLUME_STEP: f32 = 0.05;
/// Words of the jump shortcuts, by tenth of the song.
const SEEK_TENTH_WORDS: [&str; 10] = [
    "seek-0", "seek-10", "seek-20", "seek-30", "seek-40", "seek-50", "seek-60", "seek-70",
    "seek-80", "seek-90",
];
/// Pref key of the saved map.
const PREF: &str = "keybinds";

/// What a shortcut does: each one dispatches an existing `Message`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyAction {
    PlayPause,
    Next,
    Prev,
    SeekForward,
    SeekBack,
    /// Jump to this many tenths of the song (0 to 9).
    SeekTenth(u8),
    VolumeUp,
    VolumeDown,
    Mute,
    Shuffle,
    Repeat,
    Like,
    Search,
    Fullscreen,
    MiniPlayer,
    Settings,
    Back,
    Forward,
    ScaleUp,
    ScaleDown,
    ScaleReset,
    FindInPage,
}

impl KeyAction {
    /// Every action, in Settings order.
    pub(crate) const ALL: [KeyAction; 31] = [
        KeyAction::PlayPause,
        KeyAction::Next,
        KeyAction::Prev,
        KeyAction::SeekForward,
        KeyAction::SeekBack,
        KeyAction::SeekTenth(0),
        KeyAction::SeekTenth(1),
        KeyAction::SeekTenth(2),
        KeyAction::SeekTenth(3),
        KeyAction::SeekTenth(4),
        KeyAction::SeekTenth(5),
        KeyAction::SeekTenth(6),
        KeyAction::SeekTenth(7),
        KeyAction::SeekTenth(8),
        KeyAction::SeekTenth(9),
        KeyAction::VolumeUp,
        KeyAction::VolumeDown,
        KeyAction::Mute,
        KeyAction::Shuffle,
        KeyAction::Repeat,
        KeyAction::Like,
        KeyAction::Search,
        KeyAction::FindInPage,
        KeyAction::Fullscreen,
        KeyAction::MiniPlayer,
        KeyAction::Settings,
        KeyAction::ScaleUp,
        KeyAction::ScaleDown,
        KeyAction::ScaleReset,
        KeyAction::Back,
        KeyAction::Forward,
    ];

    fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|a| *a == self)
            .expect("every action is listed")
    }

    /// Stable name: the saved pref, `ctl keys` and the catalog id.
    pub(crate) fn word(self) -> &'static str {
        match self {
            KeyAction::PlayPause => "play-pause",
            KeyAction::Next => "next",
            KeyAction::Prev => "prev",
            KeyAction::SeekForward => "seek-forward",
            KeyAction::SeekBack => "seek-back",
            KeyAction::SeekTenth(n) => SEEK_TENTH_WORDS[n as usize],
            KeyAction::VolumeUp => "volume-up",
            KeyAction::VolumeDown => "volume-down",
            KeyAction::Mute => "mute",
            KeyAction::Shuffle => "shuffle",
            KeyAction::Repeat => "repeat",
            KeyAction::Like => "like",
            KeyAction::Search => "search",
            KeyAction::Fullscreen => "fullscreen",
            KeyAction::MiniPlayer => "mini-player",
            KeyAction::Settings => "settings",
            KeyAction::Back => "back",
            KeyAction::Forward => "forward",
            KeyAction::ScaleUp => "scale-up",
            KeyAction::ScaleDown => "scale-down",
            KeyAction::ScaleReset => "scale-reset",
            KeyAction::FindInPage => "find",
        }
    }

    pub(crate) fn parse(word: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|a| a.word().eq_ignore_ascii_case(word.trim()))
    }

    pub(crate) fn label(self, lang: Language) -> String {
        match self {
            KeyAction::SeekTenth(n) => lang.shortcut_seek_percent(n * 10),
            _ => lang.shortcut_action(self.word()),
        }
    }

    /// Chords a fresh install starts with (Ctrl on Linux and Windows
    /// is Cmd on macOS, where Alt+arrows move by word in text fields).
    fn defaults(self) -> [Option<Chord>; SLOTS] {
        let c = |s: &str| Chord::parse(s);
        let (a, b) = match self {
            KeyAction::PlayPause => (c("space"), None),
            KeyAction::Next => (c("n"), None),
            KeyAction::Prev => (c("p"), None),
            KeyAction::SeekForward => (c("shift+right"), None),
            KeyAction::SeekBack => (c("shift+left"), None),
            KeyAction::SeekTenth(n) => (c(&n.to_string()), None),
            // `+` is the typed character (Shift+= on US layouts, its own
            // key elsewhere, the keypad's); `=` is the same key unshifted.
            KeyAction::VolumeUp => (c("="), None),
            KeyAction::VolumeDown => (c("-"), None),
            KeyAction::ScaleUp => (c("shift+="), None),
            KeyAction::ScaleDown => (c("shift+-"), None),
            KeyAction::ScaleReset => (c("shift+0"), None),
            KeyAction::Mute => (c("m"), None),
            KeyAction::Shuffle => (c("s"), None),
            KeyAction::Repeat => (c("r"), None),
            KeyAction::Like => (c("l"), None),
            KeyAction::Search => (c("/"), None),
            KeyAction::Fullscreen => (c("f"), c("f11")),
            KeyAction::MiniPlayer => (None, None),
            KeyAction::FindInPage => (
                c(if cfg!(target_os = "macos") {
                    "super+f"
                } else {
                    "ctrl+f"
                }),
                None,
            ),
            KeyAction::Settings => (
                c(if cfg!(target_os = "macos") {
                    "super+,"
                } else {
                    "ctrl+,"
                }),
                None,
            ),
            KeyAction::Back => (
                c(if cfg!(target_os = "macos") {
                    "super+["
                } else {
                    "alt+left"
                }),
                None,
            ),
            KeyAction::Forward => (
                c(if cfg!(target_os = "macos") {
                    "super+]"
                } else {
                    "alt+right"
                }),
                None,
            ),
        };
        [a, b]
    }
}

/// The key of a chord: one character (lowercase) or a named key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChordKey {
    Char(char),
    Named(Named),
}

/// Named keys a shortcut can use, with their saved word and label.
/// Esc (cancel), Backspace and Delete (clear) and Tab (focus) are
/// never bindable, nor media keys (the desktop already routes those
/// through MPRIS, so a binding would run twice).
const NAMED: [(Named, &str, &str); 24] = [
    (Named::Space, "space", "Space"),
    (Named::Enter, "enter", "Enter"),
    (Named::ArrowLeft, "left", "Left"),
    (Named::ArrowRight, "right", "Right"),
    (Named::ArrowUp, "up", "Up"),
    (Named::ArrowDown, "down", "Down"),
    (Named::Home, "home", "Home"),
    (Named::End, "end", "End"),
    (Named::PageUp, "pageup", "Page Up"),
    (Named::PageDown, "pagedown", "Page Down"),
    (Named::Insert, "insert", "Insert"),
    (Named::F1, "f1", "F1"),
    (Named::F2, "f2", "F2"),
    (Named::F3, "f3", "F3"),
    (Named::F4, "f4", "F4"),
    (Named::F5, "f5", "F5"),
    (Named::F6, "f6", "F6"),
    (Named::F7, "f7", "F7"),
    (Named::F8, "f8", "F8"),
    (Named::F9, "f9", "F9"),
    (Named::F10, "f10", "F10"),
    (Named::F11, "f11", "F11"),
    (Named::F12, "f12", "F12"),
    (Named::Pause, "pause", "Pause"),
];

/// One key with its modifiers (Super is the Windows key, Cmd on macOS).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Chord {
    pub(crate) ctrl: bool,
    pub(crate) alt: bool,
    pub(crate) shift: bool,
    pub(crate) logo: bool,
    pub(crate) key: ChordKey,
}

impl Chord {
    /// The chord a key press makes, if a shortcut can use that key
    /// (modifier-only presses and the reserved keys give `None`): the
    /// key as printed (without Shift) plus every held modifier, so
    /// Shift with the `+` key is its own chord. Letters fold to
    /// lowercase. Recording stores this one.
    pub(crate) fn from_event(key: &Key, modifiers: Modifiers) -> Option<Self> {
        let key = match key.as_ref() {
            Key::Character(" ") => ChordKey::Named(Named::Space),
            Key::Named(named) => ChordKey::Named(NAMED.iter().find(|(n, _, _)| *n == named)?.0),
            Key::Character(s) => {
                let c = single_char(s)?;
                ChordKey::Char(c.to_lowercase().next().unwrap_or(c))
            }
            Key::Unidentified => return None,
        };
        Some(Chord {
            ctrl: modifiers.control(),
            alt: modifiers.alt(),
            shift: modifiers.shift(),
            logo: modifiers.logo(),
            key,
        })
    }

    /// The symbol Shift typed, as a chord without Shift (`+` from
    /// Shift+= on a US layout): a fallback when the key itself is not
    /// bound, so a `+` binding works on every layout. `modified` is
    /// the key with Shift applied; none with Alt or Super held (Option
    /// types other symbols on macOS) or for letters.
    pub(crate) fn typed(key: &Key, modified: &Key, modifiers: Modifiers) -> Option<Self> {
        if !modifiers.shift() || modifiers.alt() || modifiers.logo() {
            return None;
        }
        let (Key::Character(k), Key::Character(m)) = (key.as_ref(), modified.as_ref()) else {
            return None;
        };
        let t = single_char(m)?;
        if t.is_alphabetic() || t == ' ' || single_char(k) == Some(t) {
            return None;
        }
        Some(Chord {
            ctrl: modifiers.control(),
            alt: false,
            shift: false,
            logo: false,
            key: ChordKey::Char(t),
        })
    }

    /// Parse a saved chord (`ctrl+shift+k`, `space`, `f11`, `super+,`);
    /// modifier words: ctrl, alt (option), shift, super (cmd, win).
    pub(crate) fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_lowercase();
        let mut parts: Vec<&str> = s.split('+').map(str::trim).collect();
        let key = parts.pop()?;
        let key = if key.is_empty() {
            return None;
        } else if key == "plus" {
            ChordKey::Char('+')
        } else if let Some((n, _, _)) = NAMED.iter().find(|(_, w, _)| *w == key) {
            ChordKey::Named(*n)
        } else {
            let mut chars = key.chars();
            let c = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            ChordKey::Char(c)
        };
        let mut chord = Chord {
            ctrl: false,
            alt: false,
            shift: false,
            logo: false,
            key,
        };
        for m in parts {
            match m {
                "ctrl" | "control" => chord.ctrl = true,
                "alt" | "option" | "opt" => chord.alt = true,
                "shift" => chord.shift = true,
                "super" | "cmd" | "command" | "win" | "meta" | "logo" => chord.logo = true,
                _ => return None,
            }
        }
        Some(chord)
    }

    /// The saved form (what [`Chord::parse`] reads back).
    pub(crate) fn word(&self) -> String {
        let mut out = String::new();
        for (on, w) in [
            (self.ctrl, "ctrl+"),
            (self.alt, "alt+"),
            (self.shift, "shift+"),
            (self.logo, "super+"),
        ] {
            if on {
                out.push_str(w);
            }
        }
        match self.key {
            ChordKey::Char('+') => out.push_str("plus"),
            ChordKey::Char(c) => out.push(c),
            ChordKey::Named(n) => out.push_str(
                NAMED
                    .iter()
                    .find(|(k, _, _)| *k == n)
                    .map_or("", |(_, w, _)| w),
            ),
        }
        out
    }

    /// Plain text form (`ctl keys`, tests): `Ctrl+Shift+K`.
    pub(crate) fn label(&self) -> String {
        let mac = cfg!(target_os = "macos");
        let mut parts: Vec<String> = Vec::new();
        if self.ctrl {
            parts.push("Ctrl".into());
        }
        if self.alt {
            parts.push(if mac { "Option" } else { "Alt" }.into());
        }
        if self.shift {
            parts.push("Shift".into());
        }
        if self.logo {
            parts.push(if mac { "Cmd" } else { "Super" }.into());
        }
        parts.push(self.key_label());
        parts.join("+")
    }

    fn key_label(&self) -> String {
        match self.key {
            ChordKey::Char(c) => c.to_uppercase().collect(),
            ChordKey::Named(n) => NAMED
                .iter()
                .find(|(k, _, _)| *k == n)
                .map_or(String::new(), |(_, _, l)| l.to_string()),
        }
    }

    /// What the keycaps show: Shift and Alt (and Cmd on macOS) as
    /// their key icons, the rest as text (`Ctrl+`, the key).
    pub(crate) fn parts(&self) -> Vec<KeyPart> {
        let mac = cfg!(target_os = "macos");
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push(KeyPart::Text("Ctrl+".into()));
        }
        if self.alt {
            parts.push(KeyPart::Icon("option"));
        }
        if self.shift {
            parts.push(KeyPart::Icon("arrow-big-up"));
        }
        if self.logo {
            parts.push(if mac {
                KeyPart::Icon("command")
            } else {
                KeyPart::Text("Super+".into())
            });
        }
        parts.push(KeyPart::Text(self.key_label()));
        parts
    }
}

/// One piece of a keycap: a modifier's key icon, or text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum KeyPart {
    Icon(&'static str),
    Text(String),
}

/// Width of a keycap's parts at `size` (icons are `size` square, a
/// small gap after each).
pub(crate) fn parts_width(parts: &[KeyPart], size: f32) -> f32 {
    parts
        .iter()
        .map(|p| match p {
            KeyPart::Icon(_) => icon_size(size) + PART_GAP,
            KeyPart::Text(t) => button_text_width(t, size),
        })
        .sum()
}

/// Gap after a modifier icon.
pub(crate) const PART_GAP: f32 = 2.0;

/// A modifier icon beside `size` text: a bit larger, as the outline
/// glyphs read small next to letters.
pub(crate) fn icon_size(size: f32) -> f32 {
    (size * 1.3).round()
}

/// The keycap face: icons and text in a row.
pub(crate) fn parts_row<'a>(
    parts: Vec<KeyPart>,
    size: f32,
    color: iced::Color,
) -> iced::Element<'a, Message> {
    iced::widget::Row::with_children(parts.into_iter().map(|p| {
        match p {
            KeyPart::Icon(name) => iced::widget::container(btn_icon(name, icon_size(size), color))
                .padding(iced::Padding {
                    right: PART_GAP,
                    ..iced::Padding::ZERO
                })
                .into(),
            KeyPart::Text(t) => btn_text(t, size)
                .color(color)
                .wrapping(iced::widget::text::Wrapping::None)
                .into(),
        }
    }))
    .align_y(iced::alignment::Vertical::Center)
    .into()
}

fn single_char(s: &str) -> Option<char> {
    let mut chars = s.chars();
    let c = chars.next()?;
    (chars.next().is_none() && !c.is_whitespace() && !c.is_control()).then_some(c)
}

/// Every action's chords.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Keymap {
    binds: [[Option<Chord>; SLOTS]; KeyAction::ALL.len()],
}

impl Default for Keymap {
    fn default() -> Self {
        Self {
            binds: KeyAction::ALL.map(KeyAction::defaults),
        }
    }
}

impl Keymap {
    pub(crate) fn get(&self, action: KeyAction) -> &[Option<Chord>; SLOTS] {
        &self.binds[action.index()]
    }

    /// The action a chord runs.
    pub(crate) fn action_for(&self, chord: &Chord) -> Option<KeyAction> {
        KeyAction::ALL
            .into_iter()
            .find(|a| self.get(*a).iter().flatten().any(|c| c == chord))
    }

    /// Bind (or clear, with `None`) one slot. A chord moves: any other
    /// slot holding it lets it go, so one key never runs two actions.
    pub(crate) fn set(&mut self, action: KeyAction, slot: usize, chord: Option<Chord>) {
        if slot >= SLOTS {
            return;
        }
        if let Some(chord) = chord {
            for slots in self.binds.iter_mut() {
                for c in slots.iter_mut() {
                    if c.as_ref() == Some(&chord) {
                        *c = None;
                    }
                }
            }
        }
        self.binds[action.index()][slot] = chord;
    }

    /// Every slot of an action at once (`ctl keys set`).
    pub(crate) fn set_all(&mut self, action: KeyAction, chords: [Option<Chord>; SLOTS]) {
        for slot in 0..SLOTS {
            self.set(action, slot, None);
        }
        for (slot, chord) in chords.into_iter().enumerate() {
            self.set(action, slot, chord);
        }
    }

    /// Back to the defaults (a default chord held elsewhere moves back).
    pub(crate) fn reset(&mut self, action: KeyAction) {
        self.set_all(action, action.defaults());
    }

    pub(crate) fn is_default(&self, action: KeyAction) -> bool {
        *self.get(action) == action.defaults()
    }

    pub(crate) fn all_default(&self) -> bool {
        KeyAction::ALL.into_iter().all(|a| self.is_default(a))
    }

    /// The saved pref: `{"action": ["chord", ...]}` for the actions that
    /// differ from the defaults (an empty list means unbound).
    pub(crate) fn to_pref(&self) -> String {
        let mut map = serde_json::Map::new();
        for a in KeyAction::ALL {
            if !self.is_default(a) {
                let chords: Vec<serde_json::Value> = self
                    .get(a)
                    .iter()
                    .flatten()
                    .map(|c| serde_json::Value::String(c.word()))
                    .collect();
                map.insert(a.word().into(), serde_json::Value::Array(chords));
            }
        }
        serde_json::Value::Object(map).to_string()
    }

    /// Read a saved pref over the defaults; unknown actions and chords
    /// are skipped, so an old or hand-edited pref never breaks the keys.
    pub(crate) fn from_pref(pref: &str) -> Self {
        let mut map = Keymap::default();
        let Ok(serde_json::Value::Object(saved)) = serde_json::from_str(pref) else {
            return map;
        };
        // Clear every saved action first so a chord they take back from
        // a default never lingers on the action it came from.
        let saved: Vec<(KeyAction, [Option<Chord>; SLOTS])> = saved
            .iter()
            .filter_map(|(word, chords)| {
                let action = KeyAction::parse(word)?;
                let mut slots = [None; SLOTS];
                let list = chords.as_array()?;
                for (slot, chord) in list
                    .iter()
                    .filter_map(|c| c.as_str())
                    .take(SLOTS)
                    .enumerate()
                {
                    slots[slot] = Chord::parse(chord);
                }
                Some((action, slots))
            })
            .collect();
        for (action, _) in &saved {
            map.binds[action.index()] = [None; SLOTS];
        }
        for (action, slots) in saved {
            map.set_all(action, slots);
        }
        map
    }
}

/// Settings messages of the shortcuts section.
#[derive(Debug, Clone)]
pub enum KeybindMsg {
    /// Start recording a slot (the same slot again stops).
    Record(KeyAction, usize),
    /// Back to the default chords.
    Reset(KeyAction),
    ResetAll,
    /// `ctl keys set`: replace an action's chords.
    Set(KeyAction, [Option<Chord>; SLOTS]),
    /// `ctl keys press`: run an action as if its key were pressed.
    Run(KeyAction),
    /// Modifier keys changed (Alt alone shows the shortcut hints).
    Modifiers(Modifiers),
    /// `ctl keys hints`: show or hide the shortcut hints.
    Hints(bool),
}

/// Width of a chord box (fits `Ctrl+Shift+Page Down` at 12px).
const CHORD_W: f32 = 150.0;
/// Width the per-row reset button keeps, shown or not.
const RESET_W: f32 = 30.0;
/// Gap between a row's parts.
const ROW_GAP: f32 = 6.0;
/// Room an action label needs beside its boxes; narrower settings put
/// the label (with the reset) above boxes that share the full width.
const LABEL_MIN_W: f32 = 170.0;

/// Whether the label sits beside the boxes at this content width.
fn label_beside(body_w: f32) -> bool {
    body_w >= LABEL_MIN_W + SLOTS as f32 * (CHORD_W + ROW_GAP) + ROW_GAP + RESET_W
}

/// Chord box width when the label sits above (the boxes share the row).
fn stacked_chord_w(body_w: f32) -> f32 {
    ((body_w - ROW_GAP * (SLOTS - 1) as f32) / SLOTS as f32).min(CHORD_W)
}

impl AppState {
    /// A key press no widget took (see the module docs for the order).
    pub(crate) fn on_key(
        &mut self,
        key: Key,
        modified: Key,
        modifiers: Modifiers,
    ) -> iced::Task<Message> {
        if let Some((action, slot)) = self.settings.recording {
            match key.as_ref() {
                Key::Named(Named::Escape) => self.settings.recording = None,
                Key::Named(Named::Backspace | Named::Delete) => {
                    self.settings.recording = None;
                    self.keymap.set(action, slot, None);
                    self.persist_keymap();
                }
                _ => {
                    if let Some(chord) = Chord::from_event(&key, modifiers) {
                        self.settings.recording = None;
                        self.keymap.set(action, slot, Some(chord));
                        self.persist_keymap();
                    }
                }
            }
            return iced::Task::none();
        }
        // The open search suggestions own the up and down arrows.
        if self.suggest_open()
            && matches!(key.as_ref(), Key::Named(Named::ArrowUp | Named::ArrowDown))
        {
            return iced::Task::none();
        }
        match self.key_message_typed(&key, &modified, modifiers) {
            Some(msg) => self.update(msg),
            None => iced::Task::none(),
        }
    }

    /// The message a key press sends, recording aside. Back/forward
    /// also arrive as keys: many mice (vendor firmware, Solaar/logiops,
    /// Logi Options, Synapse, input remappers) send their side buttons
    /// as the Browser Back/Forward keys (XF86Back on Linux,
    /// VK_BROWSER_BACK on Windows), so those always navigate, like Esc
    /// always closes; every other key goes through the [`Keymap`].
    #[cfg(test)]
    pub(crate) fn key_message(&self, key: &Key, modifiers: Modifiers) -> Option<Message> {
        self.key_message_typed(key, key, modifiers)
    }

    /// [`Self::key_message`] with the Shift-applied key too (see
    /// [`Chord::from_event`]).
    pub(crate) fn key_message_typed(
        &self,
        key: &Key,
        modified: &Key,
        modifiers: Modifiers,
    ) -> Option<Message> {
        match key.as_ref() {
            Key::Named(Named::BrowserBack | Named::GoBack) => return Some(Message::NavBack),
            Key::Named(Named::BrowserForward) => return Some(Message::NavForward),
            Key::Named(Named::Escape) => return Some(Message::CloseContext),
            _ => {}
        }
        let chord = Chord::from_event(key, modifiers)?;
        let action = self.keymap.action_for(&chord).or_else(|| {
            let typed = Chord::typed(key, modified, modifiers)?;
            self.keymap.action_for(&typed)
        })?;
        self.action_message(action)
    }

    /// The existing message an action dispatches (`None` when it has
    /// nothing to act on, like seeking with nothing playing).
    pub(crate) fn action_message(&self, action: KeyAction) -> Option<Message> {
        Some(match action {
            KeyAction::PlayPause => Message::TogglePause,
            KeyAction::Next => Message::Next,
            KeyAction::Prev => Message::Prev,
            KeyAction::SeekForward | KeyAction::SeekBack => {
                let t = self.queue.current()?;
                let len = self.track_secs(t) as f32;
                let step = if action == KeyAction::SeekForward {
                    SEEK_STEP_SECS
                } else {
                    -SEEK_STEP_SECS
                };
                let mut to = (self.position_secs as f32 + step).max(0.0);
                if len > 0.0 {
                    to = to.min(len);
                }
                Message::SeekTo(to)
            }
            KeyAction::SeekTenth(n) => {
                self.queue.current()?;
                let len = self.audio_duration() as f32;
                // The start needs no length; the rest wait for one.
                if n > 0 && len <= 0.0 {
                    return None;
                }
                Message::SeekTo(len * n as f32 / 10.0)
            }
            KeyAction::VolumeUp => Message::SetVolume((self.volume + VOLUME_STEP).min(1.0)),
            KeyAction::VolumeDown => Message::SetVolume((self.volume - VOLUME_STEP).max(0.0)),
            KeyAction::Mute => Message::ToggleMute,
            KeyAction::Shuffle => Message::ToggleShuffle,
            KeyAction::Repeat => Message::CycleRepeat,
            KeyAction::Like => Message::Like(self.queue.current()?.id.clone()),
            KeyAction::Search => Message::FocusSearch,
            KeyAction::Fullscreen => Message::ToggleNpFullscreen,
            KeyAction::MiniPlayer => Message::ToggleMiniPlayer,
            KeyAction::Settings => Message::Settings(if self.settings.open {
                crate::settings::SettingsMsg::Close
            } else {
                crate::settings::SettingsMsg::Open(None)
            }),
            KeyAction::Back => Message::NavBack,
            KeyAction::Forward => Message::NavForward,
            KeyAction::ScaleUp => Message::UiScaleChanged(clamp_scale(self.ui_scale + SCALE_STEP)),
            KeyAction::ScaleDown => {
                Message::UiScaleChanged(clamp_scale(self.ui_scale - SCALE_STEP))
            }
            KeyAction::ScaleReset => Message::UiScaleChanged(UI_SCALE_DEFAULT),
            KeyAction::FindInPage => Message::FocusPageSearch,
        })
    }

    pub(crate) fn update_keybinds(&mut self, msg: KeybindMsg) -> iced::Task<Message> {
        match msg {
            KeybindMsg::Record(action, slot) => {
                self.close_menu();
                if self.settings.recording == Some((action, slot)) || slot >= SLOTS {
                    self.settings.recording = None;
                } else {
                    self.settings.recording = Some((action, slot));
                    // A focused field (the settings search) would keep
                    // the keys for itself.
                    return Self::unfocus_task();
                }
            }
            KeybindMsg::Reset(action) => {
                self.settings.recording = None;
                self.keymap.reset(action);
                self.persist_keymap();
            }
            KeybindMsg::ResetAll => {
                self.settings.recording = None;
                self.keymap = Keymap::default();
                self.persist_keymap();
            }
            KeybindMsg::Set(action, chords) => {
                self.settings.recording = None;
                self.keymap.set_all(action, chords);
                self.persist_keymap();
            }
            KeybindMsg::Modifiers(m) => self.set_key_hints(m),
            KeybindMsg::Hints(on) => self.key_hints = on,
            KeybindMsg::Run(action) => {
                if let Some(msg) = self.action_message(action) {
                    return self.update(msg);
                }
            }
        }
        iced::Task::none()
    }

    /// Saved keymap at launch (defaults when none is saved).
    pub(crate) fn load_keymap(&mut self, store: &LibraryStore) {
        if let Ok(Some(pref)) = store.get_pref(PREF) {
            self.keymap = Keymap::from_pref(&pref);
        }
    }

    fn persist_keymap(&self) {
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref(PREF, &self.keymap.to_pref());
        }
    }

    /// The shortcuts a settings search shows: the actions it names, else
    /// (it names the section: "keyboard") every one. Empty when it
    /// matches neither.
    pub(crate) fn keybinds_shown(&self) -> Vec<KeyAction> {
        use crate::settings::{fold, matches, SettingsSection};
        let l = self.language;
        let query = fold(&self.settings.query);
        let section = format!(
            "{} keyboard shortcuts keybinds hotkeys keys",
            SettingsSection::Shortcuts.title(l)
        );
        let named = |prefix: &str| -> Vec<KeyAction> {
            KeyAction::ALL
                .into_iter()
                .filter(|a| matches(&fold(&format!("{prefix} {}", a.label(l))), &query))
                .collect()
        };
        let hits = named("");
        if hits.is_empty() {
            named(&section)
        } else {
            hits
        }
    }

    /// The Settings shortcuts list: one row per action, two chord boxes
    /// each (click, then press keys), a reset per changed row.
    pub(crate) fn keybinds_setting(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, row, text, Space};
        use iced::{Fill, Length};
        let l = self.language;
        let body_w = self.settings_body_w();
        let beside = label_beside(body_w);
        let chord_w = if beside {
            CHORD_W
        } else {
            stacked_chord_w(body_w)
        };
        let mut list = column![text(l.shortcuts_help()).size(12).color(tk().text_muted)]
            .spacing(if beside { 6 } else { 12 });
        for action in self.keybinds_shown() {
            let label = text(action.label(l)).size(13).width(Fill);
            let reset: iced::Element<'_, Message> = if self.keymap.is_default(action) {
                Space::new().width(Length::Fixed(RESET_W)).into()
            } else {
                button(btn_icon("rotate-ccw", 14.0, tk().text_muted))
                    .style(icon_hover)
                    .on_press(Message::Keybinds(KeybindMsg::Reset(action)))
                    .padding(8)
                    .width(Length::Fixed(RESET_W))
                    .into()
            };
            let boxes = self
                .keymap
                .get(action)
                .iter()
                .enumerate()
                .map(|(slot, chord)| {
                    let recording = self.settings.recording == Some((action, slot));
                    let face: iced::Element<'_, Message> = if recording {
                        btn_text(l.shortcut_press(), 12)
                            .color(tk().accent)
                            .wrapping(iced::widget::text::Wrapping::None)
                            .into()
                    } else if let Some(c) = chord {
                        parts_row(c.parts(), 12.0, tk().text)
                    } else {
                        btn_text(l.shortcut_not_set(), 12)
                            .color(tk().text_muted)
                            .wrapping(iced::widget::text::Wrapping::None)
                            .into()
                    };
                    iced::Element::from(
                        button(
                            iced::widget::container(face)
                                .center_x(Fill)
                                .height(Length::Fixed(18.0))
                                .center_y(Length::Fixed(18.0)),
                        )
                        .style(chord_face(recording))
                        .on_press(Message::Keybinds(KeybindMsg::Record(action, slot)))
                        .padding(8)
                        .width(Length::Fixed(chord_w)),
                    )
                });
            let mid = iced::alignment::Vertical::Center;
            list = list.push(if beside {
                iced::Element::from(
                    row![label]
                        .extend(boxes)
                        .push(reset)
                        .spacing(ROW_GAP)
                        .align_y(mid),
                )
            } else {
                column![
                    row![label, reset].spacing(ROW_GAP).align_y(mid),
                    iced::widget::Row::with_children(boxes).spacing(ROW_GAP),
                ]
                .spacing(4)
                .into()
            });
        }
        let mut reset_all = button(pill_label(l.shortcut_reset_all()))
            .style(ghost_button)
            .padding([12, 16])
            .height(Length::Fixed(PILL_H));
        if !self.keymap.all_default() {
            reset_all = reset_all.on_press(Message::Keybinds(KeybindMsg::ResetAll));
        }
        list.push(Space::new().height(Length::Fixed(4.0)))
            .push(reset_all)
            .into()
    }
}

/// Chord box: the selector face, outlined in the accent while it
/// listens for keys.
fn chord_face(
    recording: bool,
) -> impl Fn(&iced::Theme, iced::widget::button::Status) -> iced::widget::button::Style {
    move |theme: &iced::Theme, status: iced::widget::button::Status| {
        let mut style = select_face(theme, status);
        if recording {
            style.border.color = tk().accent;
        }
        style
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(c: &str) -> Key {
        Key::Character(c.into())
    }

    #[test]
    fn chords_round_trip_through_their_saved_word() {
        for s in [
            "space",
            "ctrl+shift+k",
            "super+,",
            "alt+left",
            "f11",
            "=",
            "-",
            "shift+pagedown",
            "plus",
            "ctrl+plus",
        ] {
            let c = Chord::parse(s).unwrap_or_else(|| panic!("{s} parses"));
            assert_eq!(c.word(), s);
            assert_eq!(Chord::parse(&c.word()), Some(c));
        }
        assert_eq!(
            Chord::parse("Cmd+Option+P"),
            Chord::parse("alt+super+p"),
            "aliases and any order"
        );
        for bad in ["", "ctrl+", "hyper+k", "escape", "tab", "backspace", "ab"] {
            assert_eq!(Chord::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn key_presses_make_chords_and_reserved_keys_do_not() {
        let n = Chord::from_event(&press("n"), Modifiers::SHIFT).unwrap();
        assert_eq!(n.word(), "shift+n", "letters fold to lowercase");
        assert_eq!(
            Chord::from_event(&press(" "), Modifiers::empty()),
            Chord::parse("space")
        );
        assert_eq!(
            Chord::from_event(&Key::Named(Named::Space), Modifiers::empty()),
            Chord::parse("space")
        );
        for named in [
            Named::Escape,
            Named::Tab,
            Named::Backspace,
            Named::Delete,
            Named::Control,
            Named::Shift,
            Named::MediaPlayPause,
        ] {
            assert_eq!(
                Chord::from_event(&Key::Named(named), Modifiers::empty()),
                None,
                "{named:?}"
            );
        }
    }

    /// Settings content width on the narrowest card (a 360px window).
    const NARROW_BODY_W: f32 = 278.0;

    #[test]
    fn rows_fit_narrow_settings() {
        assert!(label_beside(600.0));
        assert!(!label_beside(NARROW_BODY_W));
        let w = stacked_chord_w(NARROW_BODY_W);
        assert!(SLOTS as f32 * w + ROW_GAP * (SLOTS - 1) as f32 <= NARROW_BODY_W + 0.5);
        assert_eq!(stacked_chord_w(2000.0), CHORD_W);
    }

    #[test]
    fn box_labels_fit_in_every_language() {
        // Box padding is 8px a side.
        let room = stacked_chord_w(NARROW_BODY_W) - 16.0;
        for lang in Language::ALL {
            let press = lang.shortcut_press();
            let w = button_text_width(&press, 12.0);
            assert!(w <= room, "{lang:?}: `{press}` is {w}px of {room}");
        }
        for lang in Language::ALL {
            let unset = lang.shortcut_not_set();
            let w = button_text_width(&unset, 12.0);
            assert!(w <= room, "{lang:?}: `{unset}` is {w}px of {room}");
        }
        let long = Chord::parse("ctrl+shift+pagedown").unwrap();
        assert!(parts_width(&long.parts(), 12.0) <= CHORD_W - 16.0);
        for a in KeyAction::ALL {
            for c in Keymap::default().get(a).iter().flatten() {
                assert!(parts_width(&c.parts(), 12.0) <= room, "{}", c.label());
            }
        }
    }

    #[test]
    fn shift_with_a_symbol_is_its_own_chord() {
        // The `+` key (its own key, or the keypad) and Shift with it.
        let plus = Chord::from_event(&press("+"), Modifiers::empty()).unwrap();
        assert_eq!(plus, Chord::parse("plus").unwrap());
        let shift_plus = Chord::from_event(&press("+"), Modifiers::SHIFT).unwrap();
        assert_eq!(shift_plus.word(), "shift+plus");
        // US layout: Shift+= is the chord `shift+=`, typing `+`.
        let eq = Chord::from_event(&press("="), Modifiers::SHIFT).unwrap();
        assert_eq!(eq.word(), "shift+=");
        let typed = Chord::typed(&press("="), &press("+"), Modifiers::SHIFT).unwrap();
        assert_eq!(typed, plus);
        let ctrl = Chord::typed(&press("="), &press("+"), Modifiers::CTRL | Modifiers::SHIFT);
        assert_eq!(ctrl.unwrap().word(), "ctrl+plus");
        // No typed fallback for letters, without Shift, or with Alt
        // (Option types other symbols on macOS).
        assert_eq!(
            Chord::typed(&press("n"), &press("N"), Modifiers::SHIFT),
            None
        );
        assert_eq!(
            Chord::typed(&press("+"), &press("+"), Modifiers::empty()),
            None
        );
        let alt = Modifiers::ALT | Modifiers::SHIFT;
        assert_eq!(Chord::typed(&press("l"), &press("¬"), alt), None);
        assert_eq!(
            Chord::from_event(&press("l"), alt).unwrap().word(),
            "alt+shift+l"
        );
    }

    #[test]
    fn keycaps_show_shift_and_alt_as_icons() {
        let c = Chord::parse("ctrl+alt+shift+k").unwrap();
        assert_eq!(
            c.parts(),
            vec![
                KeyPart::Text("Ctrl+".into()),
                KeyPart::Icon("option"),
                KeyPart::Icon("arrow-big-up"),
                KeyPart::Text("K".into()),
            ]
        );
        assert_eq!(
            Chord::parse("plus").unwrap().parts(),
            vec![KeyPart::Text("+".into())]
        );
    }

    #[test]
    fn labels_read_like_keycaps() {
        let c = Chord::parse("ctrl+shift+k").unwrap();
        assert_eq!(c.label(), "Ctrl+Shift+K");
        assert_eq!(Chord::parse("pagedown").unwrap().label(), "Page Down");
    }

    #[test]
    fn defaults_never_share_a_chord() {
        let map = Keymap::default();
        let mut seen = std::collections::HashSet::new();
        for a in KeyAction::ALL {
            for c in map.get(a).iter().flatten() {
                assert!(seen.insert(*c), "{} is bound twice", c.word());
            }
        }
        assert!(map.all_default());
    }

    #[test]
    fn binding_a_taken_chord_moves_it() {
        let mut map = Keymap::default();
        let n = Chord::parse("n").unwrap();
        map.set(KeyAction::Prev, 1, Some(n));
        assert_eq!(map.action_for(&n), Some(KeyAction::Prev));
        assert_eq!(map.get(KeyAction::Next), &[None, None]);
        assert!(!map.is_default(KeyAction::Next));
        map.reset(KeyAction::Next);
        assert_eq!(map.action_for(&n), Some(KeyAction::Next));
        assert_eq!(map.get(KeyAction::Prev)[1], None);
    }

    #[test]
    fn the_pref_keeps_only_changes_and_reads_back() {
        let mut map = Keymap::default();
        assert_eq!(map.to_pref(), "{}");
        map.set(KeyAction::MiniPlayer, 0, Chord::parse("ctrl+m"));
        map.set(KeyAction::PlayPause, 0, None);
        map.set(KeyAction::Like, 0, Chord::parse("space"));
        let pref = map.to_pref();
        assert_eq!(Keymap::from_pref(&pref), map, "{pref}");
        // Junk never breaks the defaults.
        assert_eq!(Keymap::from_pref("not json"), Keymap::default());
        let partly = Keymap::from_pref(r#"{"nope":["x"],"mute":["ctrl+m","what+"]}"#);
        assert_eq!(partly.get(KeyAction::Mute), &[Chord::parse("ctrl+m"), None]);
        assert!(partly.is_default(KeyAction::Next));
    }

    #[test]
    fn action_words_round_trip_and_have_labels() {
        for a in KeyAction::ALL {
            assert_eq!(KeyAction::parse(a.word()), Some(a));
            for lang in Language::ALL {
                let label = a.label(lang);
                assert!(
                    !label.is_empty() && !label.starts_with("shortcut-"),
                    "{a:?}"
                );
            }
        }
    }
}
