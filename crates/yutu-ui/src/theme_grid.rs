//! Settings, Appearance: the theme cards. One grid over three lists
//! (installed themes, the Better Lyrics store, the Winamp Skin Museum)
//! with a search field and "Show more".
//!
//! Rules:
//! - Online lists and pictures are asked for only while their list is
//!   the picked one, and only for the cards on show.
//! - Installed themes and the store are searched here; the museum is
//!   searched by its server, after a pause in typing.
//! - Closing Settings drops everything but the lists' own session
//!   caches, so the next open starts on the installed themes.

use super::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use yutu_core::skin_museum::{self as museum, MuseumPage, MuseumSkin};
use yutu_core::theme::{Base, Theme};
use yutu_core::winamp::{ClassicSkin, Sheet, Sprite, Wsz};

/// Which list the grid shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeList {
    #[default]
    Installed,
    BetterLyrics,
    Winamp,
}

/// Messages of the theme grid.
#[derive(Debug, Clone)]
pub enum ThemeGridMsg {
    List(ThemeList),
    Query(String),
    /// The pause after typing ran out (stale numbers are dropped).
    SearchDue(u64),
    More,
    /// Ask again after a failure.
    Retry,
    Skins(u64, Result<MuseumPage, String>),
    /// A card's picture: width, height, RGBA.
    Thumb(String, Option<Picture>),
    ImportSkin(MuseumSkin),
    SkinReady(u64, Result<SkinFile, String>),
    FollowSystem(bool),
    /// Which half of the system pair the cards set (true: light).
    Slot(bool),
}

/// A decoded card picture.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}x{})", self.w, self.h)
    }
}

/// A downloaded museum skin.
#[derive(Clone)]
pub struct SkinFile {
    pub(crate) skin: MuseumSkin,
    pub(crate) wsz: Vec<u8>,
    /// Its picture as a JPEG.
    pub(crate) preview: Option<Vec<u8>>,
}

impl std::fmt::Debug for SkinFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SkinFile({})", self.skin.md5)
    }
}

#[derive(Debug, Clone)]
enum Thumb {
    Loading,
    Ready(iced::widget::image::Handle),
    Failed,
}

/// What the museum answered so far for `query`.
#[derive(Debug, Default)]
struct Museum {
    query: String,
    skins: Vec<MuseumSkin>,
    offset: usize,
    end: bool,
    loading: bool,
    failed: bool,
    /// Number of the latest question.
    seq: u64,
}

impl Museum {
    fn ask(&mut self, query: &str) {
        *self = Museum {
            query: query.to_string(),
            seq: self.seq + 1,
            ..Museum::default()
        };
    }
}

/// State of the grid.
#[derive(Debug)]
pub(crate) struct ThemeGrid {
    pub(crate) list: ThemeList,
    pub(crate) query: String,
    /// Rows on show.
    rows: usize,
    /// The light half of the system pair is the one being set.
    slot_light: bool,
    thumbs: HashMap<String, Thumb>,
    museum: Museum,
    /// Why the last import failed, in words.
    pub(crate) error: Option<String>,
}

impl Default for ThemeGrid {
    fn default() -> Self {
        Self {
            list: ThemeList::Installed,
            query: String::new(),
            rows: FIRST_ROWS,
            slot_light: false,
            thumbs: HashMap::new(),
            museum: Museum::default(),
            error: None,
        }
    }
}

/// Rows before the first "Show more", and what each press adds.
const FIRST_ROWS: usize = 2;
const MORE_ROWS: usize = 3;
/// Card geometry.
const CARD_MIN_W: f32 = 150.0;
/// Card width past four columns.
const CARD_WIDE_W: f32 = 220.0;
const CARD_GAP: f32 = 8.0;
const CARD_PAD: f32 = 6.0;
/// Card pictures are 16:10, kept at twice their size on screen.
const THUMB_W: u32 = 400;
const THUMB_H: u32 = 250;
/// Skins asked for at a time.
const SKINS_PAGE: usize = 24;
/// Pause in typing before the museum is searched.
const SEARCH_PAUSE: std::time::Duration = std::time::Duration::from_millis(400);

fn wrap(msg: ThemeGridMsg) -> Message {
    Message::ThemeGrid(msg)
}

/// Where a card's picture comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
enum From {
    /// Nowhere: drawn from the theme's colors.
    Colors,
    File(PathBuf),
    Skin(PathBuf),
    Store {
        id: String,
        image: String,
    },
    Museum(String),
}

/// One card.
struct Card<'a> {
    key: String,
    name: String,
    by: Option<&'a str>,
    selected: bool,
    theme: Option<&'a Theme>,
    from: From,
    press: Message,
}

/// The cards on show and whether more follow (with how many, when
/// known).
struct Cards<'a> {
    cards: Vec<Card<'a>>,
    hidden: Option<usize>,
    more: bool,
}

/// The first `limit` cards, and how many stay out.
fn first(limit: usize, all: Vec<Card<'_>>) -> (Vec<Card<'_>>, usize) {
    let hidden = all.len().saturating_sub(limit);
    (all.into_iter().take(limit).collect(), hidden)
}

/// Theme id of a museum skin: two skins can share a name.
pub(crate) fn skin_id(skin: &MuseumSkin) -> String {
    yutu_core::theme::sanitize_id(&format!(
        "{}-{}",
        skin.name,
        skin.md5.get(..6).unwrap_or_default()
    ))
}

/// Decode a picture and cut it to the cards' shape: tall ones (a skin's
/// windows) keep their top, the others their middle.
fn cut(bytes: &[u8]) -> Option<image::DynamicImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    Some(shape(reader.decode().ok()?))
}

fn shape(img: image::DynamicImage) -> image::DynamicImage {
    let (w, h) = (img.width(), img.height());
    let (cw, ch) = if w * THUMB_H > h * THUMB_W {
        ((h * THUMB_W / THUMB_H).max(1), h)
    } else {
        (w, (w * THUMB_H / THUMB_W).max(1))
    };
    let y = if h > w { 0 } else { (h - ch) / 2 };
    let img = img.crop_imm((w - cw) / 2, y, cw, ch);
    if cw > THUMB_W {
        img.resize_exact(THUMB_W, THUMB_H, image::imageops::FilterType::Triangle)
    } else {
        img
    }
}

fn picture(img: &image::DynamicImage) -> Picture {
    let rgba = img.to_rgba8();
    Picture {
        w: rgba.width(),
        h: rgba.height(),
        rgba: rgba.into_raw(),
    }
}

/// A downloaded screenshot as the small JPEG the app keeps.
pub(crate) fn small_jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = cut(bytes)?.to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
        .encode_image(&img)
        .ok()?;
    Some(out)
}

/// A skin's main and equalizer windows, one above the other.
fn skin_picture(path: &Path) -> Option<Picture> {
    let skin = ClassicSkin::open(path).ok()?;
    let window = |sheet| {
        let b = skin.sprite(Sprite {
            sheet,
            x: 0,
            y: 0,
            w: 275,
            h: 116,
        })?;
        image::RgbaImage::from_raw(b.width, b.height, b.rgba)
    };
    let tone = skin.main_tone();
    let mut all =
        image::RgbaImage::from_pixel(275, 232, image::Rgba([tone.r, tone.g, tone.b, 255]));
    image::imageops::overlay(&mut all, &window(Sheet::Main)?, 0, 0);
    if let Some(eq) = window(Sheet::Eqmain) {
        image::imageops::overlay(&mut all, &eq, 0, 116);
    }
    // The cut keeps the middle of a wide picture: skins want the top.
    let top = image::DynamicImage::ImageRgba8(all).crop_imm(0, 0, 275, 172);
    Some(picture(&top))
}

/// Picture of an installed theme (blocking).
fn installed_picture(from: &From) -> Option<Picture> {
    match from {
        From::File(path) => {
            let size = std::fs::metadata(path).ok()?.len();
            if size > 16 * 1024 * 1024 {
                return None;
            }
            cut(&std::fs::read(path).ok()?).map(|i| picture(&i))
        }
        From::Skin(path) => skin_picture(path),
        _ => None,
    }
}

/// An online picture: from the artwork cache, else downloaded, made
/// small and kept there.
async fn online_picture(key: String, from: From) -> Option<Picture> {
    let url = format!("theme-card:{key}");
    let cached = artwork_path_for(&url);
    let bytes = match cached {
        Some(path) => tokio::task::spawn_blocking(move || std::fs::read(path).ok())
            .await
            .ok()??,
        None => {
            let raw = match &from {
                From::Store { id, image } => {
                    yutu_core::better_lyrics_theme::store_preview(id, image).await
                }
                From::Museum(md5) => museum::fetch_screenshot(md5).await,
                _ => return None,
            };
            let raw = raw
                .map_err(|e| yutu_core::app_log::warn("theme", format_args!("picture: {e}")))
                .ok()?;
            tokio::task::spawn_blocking(move || {
                let small = small_jpeg(&raw)?;
                // Our own small JPEG under a hashed name: pruned with the
                // covers (`save_artwork` only takes cover addresses).
                let dir = artwork_dir();
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::write(format!("{}.jpg", artwork_stem_in(&dir, &url)), &small);
                Some(small)
            })
            .await
            .ok()??
        }
    };
    tokio::task::spawn_blocking(move || cut(&bytes).map(|i| picture(&i)))
        .await
        .ok()?
}

impl AppState {
    /// The theme id the cards mark and change: the pick, or the half of
    /// the system pair being set.
    pub(crate) fn theme_chosen(&self) -> &str {
        match (self.theme_pick == THEME_SYSTEM, self.theme_grid.slot_light) {
            (true, true) => &self.theme_light,
            (true, false) => &self.theme_dark,
            _ => &self.active_theme().id,
        }
    }

    /// Whether the light half of the system pair is being set.
    pub(crate) fn theme_slot_light(&self) -> bool {
        self.theme_grid.slot_light
    }

    /// Pick a theme. While the app follows the system it goes to the
    /// half it is made for.
    pub(crate) fn use_theme(&mut self, id: String) -> iced::Task<Message> {
        if self.theme_pick != THEME_SYSTEM {
            return self.update(Message::ThemeSelected(id));
        }
        let light = self
            .themes
            .iter()
            .any(|t| t.id == id && t.base == Base::Light);
        self.theme_grid.slot_light = light;
        self.update(if light {
            Message::ThemeLightSelected(id)
        } else {
            Message::ThemeDarkSelected(id)
        })
    }

    /// Settings opened: the half of the system pair in use is the one
    /// the cards set first.
    pub(crate) fn theme_grid_open(&mut self) {
        self.theme_grid.slot_light = self.system_light;
    }

    /// Settings closed: pictures go, the next open starts over.
    pub(crate) fn close_theme_grid(&mut self) {
        let seq = self.theme_grid.museum.seq + 1;
        self.theme_grid = ThemeGrid::default();
        self.theme_grid.museum.seq = seq;
    }

    pub(crate) fn theme_grid_update(&mut self, msg: ThemeGridMsg) -> iced::Task<Message> {
        match msg {
            ThemeGridMsg::List(list) => {
                if self.theme_grid.list != list {
                    self.theme_grid.list = list;
                    self.theme_grid.rows = FIRST_ROWS;
                    self.theme_grid.error = None;
                    // Another try for pictures that did not arrive.
                    self.theme_grid
                        .thumbs
                        .retain(|_, t| !matches!(t, Thumb::Failed));
                }
            }
            ThemeGridMsg::Query(query) => {
                let same = query.trim() == self.theme_grid.query.trim();
                self.theme_grid.query = query;
                if !same {
                    self.theme_grid.rows = FIRST_ROWS;
                    if self.theme_grid.list == ThemeList::Winamp {
                        let m = &mut self.theme_grid.museum;
                        m.ask(self.theme_grid.query.trim());
                        m.loading = true;
                        let seq = m.seq;
                        return iced::Task::perform(
                            async { tokio::time::sleep(SEARCH_PAUSE).await },
                            move |()| wrap(ThemeGridMsg::SearchDue(seq)),
                        );
                    }
                }
            }
            ThemeGridMsg::SearchDue(seq) => {
                if seq == self.theme_grid.museum.seq {
                    return self.fetch_skins();
                }
            }
            ThemeGridMsg::More => self.theme_grid.rows += MORE_ROWS,
            ThemeGridMsg::Retry => {
                self.theme_grid.museum.failed = false;
                self.theme_store.failed = false;
            }
            ThemeGridMsg::Skins(seq, result) => {
                let m = &mut self.theme_grid.museum;
                if seq != m.seq {
                    return iced::Task::none();
                }
                m.loading = false;
                match result {
                    Ok(page) => {
                        m.offset += page.taken;
                        m.end = page.end;
                        for skin in page.skins {
                            if !m.skins.iter().any(|s| s.md5 == skin.md5) {
                                m.skins.push(skin);
                            }
                        }
                    }
                    Err(e) => {
                        yutu_core::app_log::warn("theme", format_args!("skins: {e}"));
                        m.failed = true;
                    }
                }
            }
            ThemeGridMsg::Thumb(key, picture) => {
                // Gone from the map: Settings closed meanwhile.
                if let Some(slot) = self.theme_grid.thumbs.get_mut(&key) {
                    *slot = picture.map_or(Thumb::Failed, |p| {
                        Thumb::Ready(iced::widget::image::Handle::from_rgba(p.w, p.h, p.rgba))
                    });
                }
                return iced::Task::none();
            }
            ThemeGridMsg::ImportSkin(skin) => {
                let id = skin_id(&skin);
                if self.themes.iter().any(|t| t.id == id) {
                    return self.use_theme(id);
                }
                self.theme_grid.error = None;
                let seq = self.theme_store.start(format!("skin:{}", skin.md5));
                return iced::Task::perform(
                    async move {
                        let wsz = museum::fetch_skin(&skin.md5).await?;
                        let shot = museum::fetch_screenshot(&skin.md5).await.ok();
                        let preview =
                            tokio::task::spawn_blocking(move || shot.and_then(|s| small_jpeg(&s)))
                                .await
                                .ok()
                                .flatten();
                        Ok(SkinFile { skin, wsz, preview })
                    },
                    move |r| wrap(ThemeGridMsg::SkinReady(seq, r)),
                );
            }
            ThemeGridMsg::SkinReady(seq, result) => {
                if !self.theme_store.finish(seq) {
                    return iced::Task::none();
                }
                return match result.and_then(|f| self.save_museum_skin(&f)) {
                    Ok(id) => self.theme_imported(id),
                    Err(e) => {
                        self.theme_import_error(&e);
                        iced::Task::none()
                    }
                };
            }
            ThemeGridMsg::FollowSystem(on) => {
                if on == (self.theme_pick == THEME_SYSTEM) {
                    return iced::Task::none();
                }
                let theme = self.active_theme();
                let (id, light) = (theme.id.clone(), theme.base == Base::Light);
                let pick = if on {
                    // The theme in use stays, in the half it fits.
                    let keep = if light {
                        Message::ThemeLightSelected(id)
                    } else {
                        Message::ThemeDarkSelected(id)
                    };
                    let _ = self.update(keep);
                    self.theme_grid.slot_light = self.system_light;
                    THEME_SYSTEM.to_string()
                } else {
                    id
                };
                let task = self.update(Message::ThemeSelected(pick));
                return iced::Task::batch([task, self.theme_grid_task()]);
            }
            ThemeGridMsg::Slot(light) => self.theme_grid.slot_light = light,
        }
        self.theme_grid_task()
    }

    /// A finished import: its new picture, and the theme picked.
    pub(crate) fn theme_imported(&mut self, id: String) -> iced::Task<Message> {
        self.theme_grid.thumbs.remove(&format!("mine:{id}"));
        let pick = self.use_theme(id);
        iced::Task::batch([pick, self.theme_grid_task()])
    }

    pub(crate) fn theme_import_error(&mut self, reason: &str) {
        yutu_core::app_log::warn("theme", format_args!("import: {reason}"));
        let line = self.language.theme_import_failed(reason);
        self.theme_grid.error = Some(line.clone());
        self.status = line;
    }

    fn save_museum_skin(&mut self, file: &SkinFile) -> Result<String, String> {
        let skin = Wsz::read(&file.wsz)
            .and_then(|w| ClassicSkin::from_wsz(&w))
            .map_err(|e| e.to_string())?;
        self.save_skin(
            &skin,
            &skin_id(&file.skin),
            &file.skin.name,
            &file.wsz,
            file.preview.as_deref(),
        )
    }

    /// Ask the museum for the next skins.
    fn fetch_skins(&mut self) -> iced::Task<Message> {
        let m = &mut self.theme_grid.museum;
        m.loading = true;
        m.failed = false;
        let seq = m.seq;
        iced::Task::perform(
            museum::fetch_skins(m.query.clone(), SKINS_PAGE, m.offset),
            move |r| wrap(ThemeGridMsg::Skins(seq, r)),
        )
    }

    /// Ask for what the cards on show still miss. Nothing while
    /// Settings is closed.
    pub(crate) fn theme_grid_task(&mut self) -> iced::Task<Message> {
        if !self.settings.open {
            return iced::Task::none();
        }
        let mut tasks = Vec::new();
        match self.theme_grid.list {
            ThemeList::Installed => {}
            ThemeList::BetterLyrics => {
                let s = &self.theme_store;
                if s.themes.is_empty() && !s.loading && !s.failed {
                    tasks.push(self.store_theme_update(StoreThemeMsg::Fetch));
                }
            }
            ThemeList::Winamp => {
                let want = self.theme_grid.rows * self.theme_columns();
                let query = self.theme_grid.query.trim().to_string();
                let m = &mut self.theme_grid.museum;
                if m.query != query {
                    m.ask(&query);
                }
                if m.skins.len() < want && !m.end && !m.loading && !m.failed {
                    tasks.push(self.fetch_skins());
                }
            }
        }
        let missing: Vec<(String, From)> = self
            .theme_cards()
            .cards
            .into_iter()
            .filter(|c| c.from != From::Colors && !self.theme_grid.thumbs.contains_key(&c.key))
            .map(|c| (c.key, c.from))
            .collect();
        for (key, from) in missing {
            self.theme_grid.thumbs.insert(key.clone(), Thumb::Loading);
            let name = key.clone();
            let done = move |p| wrap(ThemeGridMsg::Thumb(key.clone(), p));
            tasks.push(match from {
                From::File(_) | From::Skin(_) => iced::Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || installed_picture(&from))
                            .await
                            .ok()
                            .flatten()
                    },
                    done,
                ),
                _ => iced::Task::perform(online_picture(name, from), done),
            });
        }
        iced::Task::batch(tasks)
    }

    fn theme_columns(&self) -> usize {
        let w = self.settings_body_w();
        // Four fit a middling dialog; a big one shows more, not larger.
        let fit = |card: f32| ((w + CARD_GAP) / (card + CARD_GAP)) as usize;
        fit(CARD_MIN_W).clamp(2, 4).max(fit(CARD_WIDE_W).min(6))
    }

    /// Installed themes in card order: the two defaults, the user's
    /// own, then the other built-ins.
    fn themes_in_order(&self) -> Vec<&Theme> {
        let mut all: Vec<&Theme> = self.themes.iter().collect();
        all.sort_by_key(|t| {
            if t.id == THEME_DEFAULT || t.id == THEME_DEFAULT_LIGHT {
                0
            } else if is_builtin(&t.id) {
                2
            } else {
                1
            }
        });
        all
    }

    fn theme_cards(&self) -> Cards<'_> {
        use crate::settings::{fold, matches};
        let limit = self.theme_grid.rows * self.theme_columns();
        let query = fold(&self.theme_grid.query);
        let chosen = self.theme_chosen();
        match self.theme_grid.list {
            ThemeList::Installed => {
                let dir = themes_dir(&self.library_path);
                let following = self.theme_pick == THEME_SYSTEM;
                let (cards, hidden) = first(
                    limit,
                    self.themes_in_order()
                        .into_iter()
                        .filter(|t| {
                            !following || (t.base == Base::Light) == self.theme_grid.slot_light
                        })
                        .filter(|t| {
                            let by = t.author.as_deref().unwrap_or_default();
                            matches(&fold(&format!("{} {by}", t.name)), &query)
                        })
                        .map(|t| Card {
                            key: format!("mine:{}", t.id),
                            name: t.name.clone(),
                            by: t.author.as_deref(),
                            selected: t.id == chosen,
                            theme: Some(t),
                            from: match (&t.preview, &t.skin) {
                                (Some(file), _) => From::File(dir.join(file)),
                                (None, Some(file)) => From::Skin(dir.join(file)),
                                _ => From::Colors,
                            },
                            press: if following {
                                if self.theme_grid.slot_light {
                                    Message::ThemeLightSelected(t.id.clone())
                                } else {
                                    Message::ThemeDarkSelected(t.id.clone())
                                }
                            } else {
                                Message::ThemeSelected(t.id.clone())
                            },
                        })
                        .collect(),
                );
                Cards {
                    cards,
                    hidden: Some(hidden),
                    more: hidden > 0,
                }
            }
            ThemeList::BetterLyrics => {
                let (cards, hidden) = first(
                    limit,
                    self.theme_store
                        .themes
                        .iter()
                        .filter(|t| matches(&fold(&format!("{} {}", t.title, t.creators)), &query))
                        .map(|t| Card {
                            key: format!("store:{}", t.id),
                            name: t.title.clone(),
                            by: Some(&t.creators),
                            selected: t.local_id() == chosen,
                            theme: None,
                            from: t.image.as_ref().map_or(From::Colors, |image| From::Store {
                                id: t.id.clone(),
                                image: image.clone(),
                            }),
                            press: Message::StoreTheme(StoreThemeMsg::Import(t.id.clone())),
                        })
                        .collect(),
                );
                Cards {
                    cards,
                    hidden: Some(hidden),
                    more: hidden > 0,
                }
            }
            ThemeList::Winamp => {
                let m = &self.theme_grid.museum;
                let cards = m
                    .skins
                    .iter()
                    .take(limit)
                    .map(|s| Card {
                        key: format!("skin:{}", s.md5),
                        name: s.name.clone(),
                        by: None,
                        selected: skin_id(s) == chosen,
                        theme: None,
                        from: From::Museum(s.md5.clone()),
                        press: wrap(ThemeGridMsg::ImportSkin(s.clone())),
                    })
                    .collect();
                Cards {
                    cards,
                    hidden: None,
                    more: !m.loading && (m.skins.len() > limit || (!m.end && !m.skins.is_empty())),
                }
            }
        }
    }

    /// List chips and the search field, side by side where they fit.
    fn theme_grid_head(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, row, text_input, Row};
        let l = self.language;
        let chips = [
            (ThemeList::Installed, l.theme_installed()),
            (ThemeList::BetterLyrics, "Better Lyrics".to_string()),
            (ThemeList::Winamp, l.theme_skins()),
        ]
        .map(|(list, label)| {
            button(btn_text(label, 13))
                .style(search_chip(self.theme_grid.list == list))
                .on_press(wrap(ThemeGridMsg::List(list)))
                .padding([8, 12])
                .into()
        });
        let chips = Row::with_children(chips).spacing(8);
        let search = self.edit_menu(
            text_input(&l.theme_search(), &self.theme_grid.query)
                .style(rounded_input)
                .on_input(|q| wrap(ThemeGridMsg::Query(q)))
                .size(13)
                .width(iced::Fill)
                .padding(8),
            &self.theme_grid.query,
            Some(|q| wrap(ThemeGridMsg::Query(q))),
            false,
        );
        if self.settings_body_w() >= 520.0 {
            row![chips, container(search).width(iced::Fill)]
                .spacing(12)
                .align_y(iced::alignment::Vertical::Center)
                .into()
        } else {
            column![chips.wrap().vertical_spacing(8), search]
                .spacing(8)
                .into()
        }
    }

    /// The chips, the cards and "Show more".
    pub(crate) fn theme_grid(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, text, Row};
        let l = self.language;
        let quiet = |line: String| text(line).size(12).color(tk().text_muted);
        let mut block = column![self.theme_grid_head()].spacing(8);
        let Cards {
            cards,
            hidden,
            more,
        } = self.theme_cards();
        let loading = self.theme_list_loading();
        let failed = match self.theme_grid.list {
            ThemeList::Installed => false,
            ThemeList::BetterLyrics => self.theme_store.failed,
            ThemeList::Winamp => self.theme_grid.museum.failed,
        };
        if cards.is_empty() && !loading && !failed {
            block = block.push(quiet(l.theme_none()));
        }
        // Placeholders where the cards on their way will land.
        let coming = if loading {
            (self.theme_grid.rows * self.theme_columns()).saturating_sub(cards.len())
        } else {
            0
        };
        if cards.len() + coming > 0 {
            let n = self.theme_columns() as f32;
            let w = ((self.settings_body_w() - CARD_GAP * (n - 1.0)) / n).floor();
            let held = cards.len();
            let author = self.theme_grid.list == ThemeList::BetterLyrics;
            block = block.push(
                Row::with_children(
                    cards
                        .into_iter()
                        .enumerate()
                        .map(|(i, c)| self.theme_card(c, i, w))
                        .chain(
                            (held..held + coming).map(|i| self.theme_card_skeleton(i, w, author)),
                        ),
                )
                .spacing(CARD_GAP)
                .wrap()
                .vertical_spacing(CARD_GAP),
            );
        }
        if let Some(error) = &self.theme_grid.error {
            block = block.push(quiet(error.clone()));
        }
        if failed {
            block = block.push(
                dialog_button(l.theme_store_failed(), ghost_button)
                    .on_press(wrap(ThemeGridMsg::Retry)),
            );
        } else if more && !loading {
            let label = hidden.map_or_else(|| l.show_more(), |n| l.show_more_count(n));
            block =
                block.push(dialog_button(label, ghost_button).on_press(wrap(ThemeGridMsg::More)));
        }
        block.into()
    }

    /// The picked list is on its way.
    fn theme_list_loading(&self) -> bool {
        match self.theme_grid.list {
            ThemeList::Installed => false,
            ThemeList::BetterLyrics => self.theme_store.loading,
            ThemeList::Winamp => self.theme_grid.museum.loading,
        }
    }

    /// Cards or pictures of the grid are still placeholders.
    pub(crate) fn theme_grid_pending(&self) -> bool {
        self.settings.open
            && (self.theme_list_loading()
                || self
                    .theme_grid
                    .thumbs
                    .values()
                    .any(|t| matches!(t, Thumb::Loading)))
    }

    /// Width and height of a card's picture.
    fn theme_face_size(w: f32) -> (f32, f32) {
        let inner = w - 2.0 * CARD_PAD;
        (inner, (inner * THUMB_H as f32 / THUMB_W as f32).round())
    }

    /// A card not here yet: picture, name and (in lists that have one)
    /// author, in the sizes of [`Self::theme_card`].
    fn theme_card_skeleton(&self, i: usize, w: f32, author: bool) -> iced::Element<'_, Message> {
        use iced::widget::{column, container};
        let (inner, h) = Self::theme_face_size(w);
        let line = |tenths, size: f32| {
            container(self.skel_line(tenths, size - 3.0, i))
                .height(Self::text_h(size))
                .align_y(iced::alignment::Vertical::Center)
        };
        let widths = [7, 5, 8, 6];
        container(
            column![
                self.skel_block_r(iced::Length::Fixed(inner), h, i, theme_face_r()),
                line(widths[i % widths.len()], 13.0),
                author.then(|| line(4, 11.0)),
            ]
            .spacing(6),
        )
        .width(w)
        .padding(CARD_PAD)
        .into()
    }

    fn theme_card(&self, card: Card<'_>, i: usize, w: f32) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, image, text, Space};
        let (inner, h) = Self::theme_face_size(w);
        let radius = theme_face_r();
        let face: iced::Element<'_, Message> =
            match (self.theme_grid.thumbs.get(&card.key), card.theme) {
                (Some(Thumb::Ready(handle)), _) => image(handle.clone())
                    .width(inner)
                    .height(h)
                    .content_fit(iced::ContentFit::Cover)
                    .border_radius(radius)
                    .into(),
                (Some(Thumb::Loading), _) => {
                    self.skel_block_r(iced::Length::Fixed(inner), h, i, radius)
                }
                (_, None) => container(Space::new())
                    .width(inner)
                    .height(h)
                    .style(move |_: &iced::Theme| iced::widget::container::Style {
                        background: Some(tk().surface_hover.into()),
                        border: iced::Border::default().rounded(radius),
                        ..Default::default()
                    })
                    .into(),
                (_, Some(theme)) => theme_sketch(theme, inner, h, radius),
            };
        let name = if self.theme_store.importing.as_deref() == Some(&card.key) {
            self.language.theme_store_importing()
        } else {
            card.name
        };
        let mut body = column![
            face,
            text(fit_lines(&name, inner, 13.0, 1))
                .size(13)
                .color(tk().text)
                .wrapping(iced::widget::text::Wrapping::None),
        ]
        .spacing(6);
        if let Some(by) = card.by {
            body = body.push(
                text(fit_lines(by, inner, 11.0, 1))
                    .size(11)
                    .color(tk().text_muted)
                    .wrapping(iced::widget::text::Wrapping::None),
            );
        }
        button(body)
            .width(w)
            .padding(CARD_PAD)
            .style(card_button(card.selected))
            .on_press(card.press)
            .into()
    }

    /// `ctl theme skins`.
    pub(crate) fn control_theme_skins(&self) -> serde_json::Value {
        let m = &self.theme_grid.museum;
        serde_json::json!({
            "query": m.query,
            "loading": m.loading,
            "failed": m.failed,
            "importing": self.theme_store.importing.is_some(),
            "skins": m.skins.iter().map(|s| serde_json::json!({
                "id": s.md5,
                "name": s.name,
                "imported": self.themes.iter().any(|t| t.id == skin_id(s)),
            })).collect::<Vec<_>>(),
        })
    }

    /// `ctl theme skins [words]`: the first call asks, the next ones
    /// read the answer.
    pub(crate) fn control_find_skins(&mut self, query: &str) -> iced::Task<Message> {
        let m = &mut self.theme_grid.museum;
        if m.query != query {
            m.ask(query);
        }
        if m.skins.is_empty() && !m.end && !m.loading {
            return self.fetch_skins();
        }
        iced::Task::none()
    }

    /// The museum skin with this id, when a list named it.
    pub(crate) fn museum_skin(&self, md5: &str) -> Option<MuseumSkin> {
        self.theme_grid
            .museum
            .skins
            .iter()
            .find(|s| s.md5 == md5)
            .cloned()
    }
}

/// Corners of a card's picture.
fn theme_face_r() -> f32 {
    (card_r(8.0) - CARD_PAD).max(4.0)
}

/// Card look: a surface step under the pointer, an outline when picked.
fn card_button(
    selected: bool,
) -> impl Fn(&iced::Theme, iced::widget::button::Status) -> iced::widget::button::Style {
    use iced::widget::button::Status;
    move |_: &iced::Theme, status: Status| iced::widget::button::Style {
        background: matches!(status, Status::Hovered | Status::Pressed)
            .then(|| tk().surface_hover.into()),
        text_color: tk().text,
        border: iced::Border {
            color: if selected {
                tk().text
            } else {
                iced::Color::TRANSPARENT
            },
            width: if selected { 2.0 } else { 0.0 },
            radius: card_r(8.0).into(),
        },
        ..Default::default()
    }
}

/// A theme's look in miniature, in its own colors: sidebar, covers and
/// the player bar.
fn theme_sketch(theme: &Theme, w: f32, h: f32, radius: f32) -> iced::Element<'static, Message> {
    use iced::widget::{column, container, row, Space};
    use iced::Fill;
    let p = &theme.palette;
    let shape = theme.style.shape;
    let block = |bw: f32, bh: f32, color: iced::Color, r: f32| -> iced::Element<'static, Message> {
        container(Space::new())
            .width(bw)
            .height(bh)
            .style(move |_: &iced::Theme| iced::widget::container::Style {
                background: Some(color.into()),
                border: iced::Border::default().rounded(r),
                ..Default::default()
            })
            .into()
    };
    let (text, muted) = (to_color(p.text), to_color(p.text_muted));
    let panel = |color: iced::Color, r: f32| {
        move |_: &iced::Theme| iced::widget::container::Style {
            background: Some(color.into()),
            border: iced::Border::default().rounded(r),
            ..Default::default()
        }
    };
    let gap = 4.0;
    let bar_h = (h * 0.2).round();
    let side_w = (w * 0.24).round();
    let art = ((w - side_w - 5.0 * gap) / 3.0 - 2.0).floor().max(4.0);
    let art_r = (shape.art / 3.0).min(art / 2.0);
    let side = container(
        column![
            block(side_w * 0.6, 3.0, text, 1.5),
            block(side_w * 0.45, 3.0, muted, 1.5),
            block(side_w * 0.55, 3.0, muted, 1.5),
        ]
        .spacing(5),
    )
    .width(side_w)
    .height(Fill)
    .padding(6)
    .style(panel(to_color(p.panel), (shape.panel / 3.0).min(8.0)));
    let arts = || {
        row![
            block(art, art, to_color(p.surface), art_r),
            block(art, art, to_color(p.surface), art_r),
            block(art, art, to_color(p.surface), art_r),
        ]
        .spacing(gap)
    };
    let main = column![block(art, 4.0, text, 2.0), arts()]
        .spacing(6)
        .padding(iced::Padding::ZERO.top(6));
    let play = (bar_h - 8.0).max(6.0);
    let bar = container(
        row![
            block(play, play, to_color(p.play_button), play / 2.0),
            block(w * 0.3, 3.0, to_color(p.accent), 1.5),
            block(w * 0.25, 3.0, muted, 1.5),
        ]
        .spacing(6)
        .align_y(iced::alignment::Vertical::Center),
    )
    .width(Fill)
    .height(bar_h)
    .padding([0, 6])
    .align_y(iced::alignment::Vertical::Center)
    .style(panel(
        to_color(p.player_bar),
        (shape.panel / 3.0).min(bar_h / 2.0),
    ));
    container(column![row![side, main].spacing(gap * 2.0).height(Fill), bar].spacing(gap))
        .width(w)
        .height(h)
        .padding(gap)
        .clip(true)
        .style(panel(to_color(p.window), radius))
        .into()
}

#[cfg(test)]
impl AppState {
    /// Load the installed cards' pictures at once (snapshots).
    pub(crate) fn load_theme_pictures_now(&mut self) {
        let wanted: Vec<_> = self
            .theme_cards()
            .cards
            .into_iter()
            .map(|c| (c.key, c.from))
            .collect();
        for (key, from) in wanted {
            if let Some(p) = installed_picture(&from) {
                self.theme_grid.thumbs.insert(key.clone(), Thumb::Loading);
                let _ = self.theme_grid_update(ThemeGridMsg::Thumb(key, Some(p)));
            }
        }
    }

    /// Names on the cards, and whether more follow.
    pub(crate) fn theme_card_names(&self) -> (Vec<String>, bool) {
        let c = self.theme_cards();
        (c.cards.into_iter().map(|c| c.name).collect(), c.more)
    }

    /// The name on the marked card.
    pub(crate) fn theme_card_marked(&self) -> Option<String> {
        self.theme_cards()
            .cards
            .into_iter()
            .find(|c| c.selected)
            .map(|c| c.name)
    }

    pub(crate) fn museum_seq(&self) -> u64 {
        self.theme_grid.museum.seq
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(w, h, image::Rgb([9, 9, 9]))
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn pictures_are_cut_to_the_cards_shape() {
        for (size, want) in [
            ((1600, 900), (400, 250)),
            ((1000, 1000), (400, 250)),
            ((275, 348), (275, 171)),
            ((16, 10), (16, 10)),
            ((1, 1), (1, 1)),
        ] {
            let img = cut(&png(size.0, size.1)).unwrap();
            assert_eq!((img.width(), img.height()), want, "{size:?}");
        }
        assert!(cut(b"not a picture").is_none());
        let jpeg = small_jpeg(&png(1600, 900)).unwrap();
        assert!(jpeg.starts_with(&[0xFF, 0xD8]));
    }

    #[test]
    fn skins_that_share_a_name_get_their_own_id() {
        let skin = |md5: &str| MuseumSkin {
            md5: md5.into(),
            name: "Cool Skin!".into(),
        };
        let a = skin_id(&skin("5e4f10275dcb1fb211d4a8b4f1bda236"));
        assert_ne!(a, skin_id(&skin("6e4f10275dcb1fb211d4a8b4f1bda236")));
        assert!(a.starts_with("cool-skin") && a.ends_with("5e4f10"), "{a}");
    }

    /// Real pictures of both online lists, kept in the artwork cache.
    #[tokio::test]
    #[ignore = "network"]
    async fn live_pictures_load() {
        let store = yutu_core::better_lyrics_theme::fetch_store().await.unwrap();
        let mut from: Vec<(String, From)> = store
            .into_iter()
            .filter_map(|t| {
                Some((
                    format!("live-store:{}", t.id),
                    From::Store {
                        id: t.id,
                        image: t.image?,
                    },
                ))
            })
            .collect();
        assert!(from.len() > 20);
        let page = museum::fetch_skins(String::new(), 8, 0).await.unwrap();
        for s in page.skins {
            from.push((format!("live-skin:{}", s.md5), From::Museum(s.md5)));
        }
        for (key, from) in from {
            let p = online_picture(key.clone(), from).await;
            println!("{key}: {p:?}");
            assert!(p.is_some(), "{key}");
        }
    }
}
