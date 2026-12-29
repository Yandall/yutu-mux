//! Settings, Downloads: the folder, the Downloads playlist, music
//! videos, and what takes the space, with its removal.

use super::*;
use crate::download_files::size_text;
use crate::download_videos;
use crate::downloads::{DownloadGroup, DownloadMsg};

/// Rows the list of downloads grows by.
const LIST_PAGE: usize = 30;
/// The folder's path keeps at least this much beside its buttons.
const FOLDER_MIN_W: f32 = 180.0;
const STORAGE_BAR_H: f32 = 10.0;

fn hint(label: String) -> iced::Element<'static, Message> {
    iced::widget::text(label)
        .size(12)
        .color(tk().text_muted)
        .into()
}

fn pill(label: String, on_press: Option<Message>) -> iced::Element<'static, Message> {
    iced::widget::button(pill_label(label))
        .style(ghost_button)
        .on_press_maybe(on_press)
        .padding([12, 16])
        .height(iced::Length::Fixed(PILL_H))
        .into()
}

fn pills(items: Vec<iced::Element<'_, Message>>) -> iced::Element<'_, Message> {
    iced::widget::Row::with_children(items)
        .spacing(8)
        .width(iced::Fill)
        .wrap()
        .vertical_spacing(8)
        .into()
}

/// Parts of the bar, out of 1000: every kind in use keeps a visible
/// sliver, however large the disk.
fn storage_parts(kinds: &[u64], free: u64) -> (Vec<u16>, u16) {
    const WHOLE: u16 = 1000;
    const SLIVER: u16 = 8;
    let total = kinds.iter().sum::<u64>() + free;
    let parts: Vec<u16> = kinds
        .iter()
        .map(|&bytes| match bytes {
            0 => 0,
            _ => ((bytes as f64 / total as f64 * f64::from(WHOLE)) as u16).max(SLIVER),
        })
        .collect();
    let rest = match free {
        0 => 0,
        _ => WHOLE.saturating_sub(parts.iter().sum()).max(SLIVER),
    };
    (parts, rest)
}

/// What the downloads use, filling up the space they could.
fn storage_bar(
    kinds: &[(String, u64, iced::Color)],
    free: Option<u64>,
) -> iced::Element<'static, Message> {
    use iced::widget::{container, Row, Space};
    let bytes: Vec<u64> = kinds.iter().map(|(_, b, _)| *b).collect();
    let (parts, rest) = storage_parts(&bytes, free.unwrap_or(0));
    let mut bar = Row::new().spacing(1).height(iced::Fill);
    for (part, (_, _, color)) in parts.into_iter().zip(kinds) {
        if part > 0 {
            let color = *color;
            bar = bar.push(
                container(Space::new())
                    .width(iced::Length::FillPortion(part))
                    .height(iced::Fill)
                    .style(move |_| container::Style::default().background(color)),
            );
        }
    }
    if rest > 0 {
        bar = bar.push(Space::new().width(iced::Length::FillPortion(rest)));
    }
    container(bar)
        .width(iced::Fill)
        .height(STORAGE_BAR_H)
        .style(|_| container::Style::default().background(tk().surface_active))
        .into()
}

/// The bar's colors with their sizes.
fn storage_legend(
    kinds: Vec<(String, u64, iced::Color)>,
    free: Option<(String, u64)>,
) -> iced::Element<'static, Message> {
    use iced::widget::{container, row, text, Space};
    kinds
        .into_iter()
        .chain(free.map(|(label, bytes)| (label, bytes, tk().surface_active)))
        .map(|(label, bytes, color)| {
            row![
                container(Space::new().width(8).height(8)).style(move |_| {
                    container::Style {
                        border: iced::Border {
                            color: tk().outline_strong,
                            width: 1.0,
                            radius: 4.0.into(),
                        },
                        ..container::Style::default().background(color)
                    }
                }),
                text(format!("{label} {}", size_text(bytes)))
                    .size(12)
                    .color(tk().text_muted)
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(6)
            .align_y(iced::alignment::Vertical::Center)
            .into()
        })
        .collect::<iced::widget::Row<'static, Message>>()
        .spacing(16)
        .wrap()
        .vertical_spacing(4)
        .into()
}

impl AppState {
    /// The folder, with Open and Change beside it (below it when there
    /// is no room).
    pub(crate) fn download_folder_setting(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, row, text};
        let l = self.language;
        let d = &self.downloads;
        let mut block = column![
            text(l.download_folder()).size(13),
            text(d.dir.to_string_lossy().into_owned())
                .size(12)
                .color(tk().text_muted)
                .wrapping(text::Wrapping::Glyph),
        ]
        .spacing(6)
        .width(iced::Fill);
        if d.is_moving() {
            return block.push(hint(l.moving_downloads())).into();
        }
        if !d.available {
            block = block.push(hint(l.download_folder_missing()));
        }
        let act = |msg| Message::Downloads(msg);
        let mut labels = vec![(l.open_folder(), DownloadMsg::OpenFolder)];
        if cfg!(feature = "file-picker") {
            labels.push((l.change_folder(), DownloadMsg::PickFolder));
        }
        if !d.is_default_dir() {
            labels.push((l.default_folder(), DownloadMsg::ResetFolder));
        }
        let buttons_w: f32 = labels
            .iter()
            .map(|(label, _)| button_text_width(label, 12.0) + 2.0 * 16.0 + 8.0)
            .sum();
        let buttons = labels
            .into_iter()
            .map(|(label, msg)| pill(label, Some(act(msg))))
            .collect();
        let block = if self.settings_body_w().min(SETTINGS_INPUT_W) - buttons_w >= FOLDER_MIN_W {
            row![block, iced::widget::Row::with_children(buttons).spacing(8)]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center)
                .into()
        } else {
            block.push(pills(buttons)).into()
        };
        settings_input(block)
    }

    pub(crate) fn downloaded_playlist_setting(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, toggler};
        column![
            toggler(self.downloads.show_playlist)
                .label(self.language.downloaded_playlist_label())
                .on_toggle(|on| Message::Downloads(DownloadMsg::ShowPlaylist(on)))
                .style(red_toggle),
            hint(self.language.downloaded_playlist_hint()),
        ]
        .spacing(4)
        .into()
    }

    pub(crate) fn download_videos_setting(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, text, toggler};
        let block = column![
            toggler(self.downloads.videos_on)
                .label(self.language.download_videos())
                .on_toggle(|on| Message::Downloads(DownloadMsg::Videos(on)))
                .style(red_toggle),
            hint(self.language.download_videos_hint()),
        ]
        .spacing(4);
        if !self.downloads.videos_on {
            return block.into();
        }
        let quality = crate::video_view::quality_label(self.download_quality());
        column![
            block,
            column![
                text(self.language.video_quality()).size(13),
                self.settings_select(SelectMenu::DownloadQuality, quality),
            ]
            .spacing(6),
        ]
        .spacing(12)
        .into()
    }

    /// Space by kind beside the free space, and the ways to free it.
    pub(crate) fn download_storage_setting(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, row, text};
        use iced::Fill;
        let l = self.language;
        let d = &self.downloads;
        let (songs, videos) = d.used();
        let lyrics = d.lyrics_bytes;
        let mut kinds = vec![(l.filter_songs(), songs, tk().accent)];
        if download_videos::AVAILABLE {
            kinds.push((l.filter_videos(), videos, storage_video_color()));
        }
        kinds.push((l.lyrics_section(), lyrics, tk().text_muted));
        let usage = column![
            row![
                text(l.storage_used()).size(13).width(Fill),
                text(size_text(songs + videos + lyrics)).size(13),
            ],
            storage_bar(&kinds, d.free_bytes),
            storage_legend(kinds, d.free_bytes.map(|free| (l.storage_free(), free))),
        ]
        .spacing(8);
        let mut block = column![settings_input(usage.into())].spacing(12);
        if d.collections.is_empty() && d.singles().is_empty() {
            return block.into();
        }
        block = block.push(self.removal_buttons(videos > 0));
        let caret = if d.listed {
            "chevron-up"
        } else {
            "chevron-down"
        };
        let label = if d.listed {
            l.show_less()
        } else {
            l.show_all()
        };
        block = block.push(
            button(
                row![
                    text(label).size(13).wrapping(text::Wrapping::None),
                    btn_icon(caret, 14.0, tk().text_muted),
                ]
                .spacing(6)
                .align_y(iced::alignment::Vertical::Center),
            )
            .style(row_click)
            .on_press(Message::Downloads(DownloadMsg::List(!d.listed)))
            .padding([4, 0]),
        );
        if d.listed {
            block = block.push(settings_input(self.download_list()));
        }
        block.into()
    }

    /// Delete videos and Clear all: each fills up while held down and
    /// acts once full; letting go or moving off it cancels.
    fn removal_buttons(&self, videos: bool) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area};
        let l = self.language;
        let d = &self.downloads;
        let hold = |label: String, group: DownloadGroup| {
            let filled = d
                .holding
                .filter(|(held, _)| *held == group)
                .map_or(0.0, |(_, filled)| filled);
            let busy = d.busy();
            let face = container(pill_label(label))
                .padding([0, 16])
                .center_y(PILL_H)
                .style(move |_| danger_hold(filled, busy));
            if busy {
                return face.into();
            }
            let msg = |held| Message::Downloads(DownloadMsg::Hold(held));
            mouse_area(face)
                .on_press(msg(Some(group)))
                .on_release(msg(None))
                .on_exit(msg(None))
                .interaction(iced::mouse::Interaction::Pointer)
                .into()
        };
        let mut items = Vec::new();
        if videos {
            items.push(hold(l.remove_all_videos(), DownloadGroup::Videos));
        }
        items.push(hold(l.remove_all_downloads(), DownloadGroup::Everything));
        if d.hold_hint {
            items.push(container(hint(l.hold_to_confirm())).center_y(PILL_H).into());
        }
        pills(items)
    }

    /// Every playlist and album, then the songs saved by themselves
    /// under one row that opens; each with its size and a button to
    /// remove it.
    fn download_list(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, row, text};
        use iced::Fill;
        let d = &self.downloads;
        let singles = d.singles();
        let lines = |title: String, sub: String, bytes: u64| {
            column![
                text(title).size(13).wrapping(text::Wrapping::None),
                text(format!("{sub} · {}", size_text(bytes)))
                    .size(12)
                    .color(tk().text_muted)
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(2)
            .width(Fill)
            .clip(true)
        };
        let entry = |label: iced::Element<'static, Message>, remove: DownloadMsg| {
            row![
                label,
                button(btn_icon("trash", 14.0, tk().text_muted))
                    .style(icon_hover)
                    .on_press_maybe((!d.busy()).then_some(Message::Downloads(remove)))
                    .padding(8),
            ]
            .spacing(8)
            .align_y(iced::alignment::Vertical::Center)
            .into()
        };
        let shown = d.list_pages * LIST_PAGE;
        let mut total = d.collections.len();
        let mut rows: Vec<iced::Element<'_, Message>> = d
            .collections
            .iter()
            .take(shown)
            .map(|c| {
                let sub = match c.kind {
                    yutu_core::OfflineKind::Album if !c.subtitle.is_empty() => c.subtitle.clone(),
                    _ => self.language.playlist_sub(c.track_ids.len()),
                };
                entry(
                    lines(c.title.clone(), sub, d.used_by(&c.track_ids)).into(),
                    DownloadMsg::RemoveCollection(c.id.clone()),
                )
            })
            .collect();
        if !singles.is_empty() {
            total += 1;
            if total <= shown {
                let bytes = d.used_by(singles.iter().map(|r| &r.id));
                let caret = if d.songs_open {
                    "chevron-up"
                } else {
                    "chevron-down"
                };
                let label = button(
                    row![
                        lines(
                            self.language.filter_songs(),
                            self.language.song_count(singles.len()),
                            bytes,
                        ),
                        btn_icon(caret, 14.0, tk().text_muted),
                    ]
                    .spacing(8)
                    .align_y(iced::alignment::Vertical::Center),
                )
                .style(row_click)
                .on_press(Message::Downloads(DownloadMsg::ListSongs(!d.songs_open)))
                .padding(0)
                .width(Fill);
                rows.push(entry(label.into(), DownloadMsg::RemoveSongs));
            }
            if d.songs_open {
                let left = shown.saturating_sub(total);
                total += singles.len();
                rows.extend(singles.into_iter().take(left).map(|r| {
                    let (title, artist) = self
                        .find_track(&r.id)
                        .map_or_else(|| (r.id.clone(), String::new()), |t| (t.title, t.artist));
                    let label = lines(title, artist, d.used_by([&r.id]));
                    iced::widget::container(entry(
                        label.into(),
                        DownloadMsg::RemoveSong(r.id.clone()),
                    ))
                    .padding(iced::Padding::ZERO.left(16))
                    .into()
                }));
            }
        }
        if total > shown {
            rows.push(pill(
                self.language.show_more_count(total - shown),
                Some(Message::Downloads(DownloadMsg::ListMore)),
            ));
        }
        column(rows).spacing(8).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_bar_shows_small_downloads_on_a_large_disk() {
        let (parts, free) = storage_parts(&[175_000_000, 0, 135_000], 500_000_000_000);
        assert!(parts[0] > 0 && parts[1] == 0 && parts[2] > 0);
        assert!(free > 950);
        // No free space known or left: the downloads fill it.
        let (parts, free) = storage_parts(&[300, 100], 0);
        assert_eq!((parts, free), (vec![750, 250], 0));
        assert_eq!(storage_parts(&[0, 0], 0), (vec![0, 0], 0));
    }
}
