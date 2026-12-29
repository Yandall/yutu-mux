//! Settings, Downloads: the folder, the Downloads playlist, music
//! videos, and what takes the space, with its removal.

use super::*;
use crate::download_files::size_text;
use crate::download_videos;
use crate::downloads::{DownloadGroup, DownloadMsg};

/// Rows the list of downloads grows by.
const LIST_PAGE: usize = 30;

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

impl AppState {
    /// The folder, with Open and Change.
    pub(crate) fn download_folder_setting(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, text};
        let l = self.language;
        let d = &self.downloads;
        let mut block = column![
            text(l.download_folder()).size(13),
            text(d.dir.to_string_lossy().into_owned())
                .size(12)
                .color(tk().text_muted)
                .wrapping(text::Wrapping::Glyph),
        ]
        .spacing(6);
        if d.is_moving() {
            block = block.push(hint(l.moving_downloads()));
            return block.into();
        }
        if !d.available {
            block = block.push(hint(l.download_folder_missing()));
        }
        let act = |msg| Message::Downloads(msg);
        let mut buttons = vec![pill(l.open_folder(), Some(act(DownloadMsg::OpenFolder)))];
        if cfg!(feature = "file-picker") {
            buttons.push(pill(l.change_folder(), Some(act(DownloadMsg::PickFolder))));
        }
        if !d.is_default_dir() {
            buttons.push(pill(
                l.default_folder(),
                Some(act(DownloadMsg::ResetFolder)),
            ));
        }
        block.push(pills(buttons)).into()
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
        use iced::widget::{column, toggler};
        column![
            toggler(self.downloads.videos_on)
                .label(self.language.download_videos())
                .on_toggle(|on| Message::Downloads(DownloadMsg::Videos(on)))
                .style(red_toggle),
            hint(self.language.download_videos_hint()),
        ]
        .spacing(4)
        .into()
    }

    /// Space by kind, and the ways to free it.
    pub(crate) fn download_storage_setting(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, row, text};
        use iced::Fill;
        let l = self.language;
        let d = &self.downloads;
        let (songs, videos) = d.used();
        let lyrics = d.lyrics_bytes;
        let line = |label: String, bytes: u64| {
            row![
                text(label).size(13).color(tk().text_muted).width(Fill),
                text(size_text(bytes)).size(13),
            ]
        };
        let mut sizes = column![
            row![
                text(l.storage_used()).size(13).width(Fill),
                text(size_text(songs + videos + lyrics)).size(13),
            ],
            line(l.filter_songs(), songs),
        ]
        .spacing(6);
        if download_videos::AVAILABLE {
            sizes = sizes.push(line(l.filter_videos(), videos));
        }
        sizes = sizes.push(line(l.lyrics_section(), lyrics));
        let mut block = column![settings_input(sizes.into())].spacing(12);
        if d.collections.is_empty() && d.singles().is_empty() {
            return block.into();
        }
        let act = |msg| (!d.busy()).then_some(Message::Downloads(msg));
        if let Some(group) = d.asking {
            let ask = match group {
                DownloadGroup::Videos => l.remove_all_videos_ask(),
                DownloadGroup::Everything => l.remove_all_downloads_ask(),
            };
            block = block.push(text(ask).size(13)).push(pills(vec![
                pill(l.new_playlist_cancel(), act(DownloadMsg::Ask(None))),
                iced::widget::button(pill_label(l.remove_word()))
                    .style(accent_button)
                    .on_press_maybe(act(DownloadMsg::RemoveAll(group)))
                    .padding([12, 16])
                    .height(iced::Length::Fixed(PILL_H))
                    .into(),
            ]));
            return block.into();
        }
        let mut buttons = vec![
            pill(
                if d.listed {
                    l.hide_downloads()
                } else {
                    l.show_all()
                },
                Some(Message::Downloads(DownloadMsg::List(!d.listed))),
            ),
            pill(
                l.remove_all_downloads(),
                act(DownloadMsg::Ask(Some(DownloadGroup::Everything))),
            ),
        ];
        if videos > 0 {
            buttons.push(pill(
                l.remove_all_videos(),
                act(DownloadMsg::Ask(Some(DownloadGroup::Videos))),
            ));
        }
        block = block.push(pills(buttons));
        if d.listed {
            block = block.push(settings_input(self.download_list()));
        }
        block.into()
    }

    /// Every playlist, album and single song, each with its size and a
    /// button to remove it.
    fn download_list(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, row, text};
        use iced::Fill;
        let d = &self.downloads;
        let shown = d.list_pages * LIST_PAGE;
        let singles = d.singles();
        let total = d.collections.len() + singles.len();
        let entry = |title: String, sub: String, bytes: u64, remove: DownloadMsg| {
            row![
                column![
                    text(title).size(13).wrapping(text::Wrapping::None),
                    text(format!("{sub} · {}", size_text(bytes)))
                        .size(12)
                        .color(tk().text_muted)
                        .wrapping(text::Wrapping::None),
                ]
                .spacing(2)
                .width(Fill)
                .clip(true),
                button(btn_icon("trash", 14.0, tk().text_muted))
                    .style(icon_hover)
                    .on_press_maybe((!d.busy()).then_some(Message::Downloads(remove)))
                    .padding(8),
            ]
            .spacing(8)
            .align_y(iced::alignment::Vertical::Center)
            .into()
        };
        let mut rows: Vec<iced::Element<'_, Message>> = d
            .collections
            .iter()
            .take(shown)
            .map(|c| {
                let count = c.track_ids.len();
                let sub = match c.kind {
                    yutu_core::OfflineKind::Album if !c.subtitle.is_empty() => c.subtitle.clone(),
                    _ => self.language.playlist_sub(count),
                };
                entry(
                    c.title.clone(),
                    sub,
                    d.used_by(&c.track_ids),
                    DownloadMsg::RemoveCollection(c.id.clone()),
                )
            })
            .collect();
        let left = shown.saturating_sub(d.collections.len());
        rows.extend(singles.into_iter().take(left).map(|r| {
            let (title, artist) = self
                .find_track(&r.id)
                .map_or_else(|| (r.id.clone(), String::new()), |t| (t.title, t.artist));
            entry(
                title,
                artist,
                d.used_by([&r.id]),
                DownloadMsg::RemoveSong(r.id.clone()),
            )
        }));
        if total > shown {
            rows.push(pill(
                self.language.show_more_count(total - shown),
                Some(Message::Downloads(DownloadMsg::ListMore)),
            ));
        }
        column(rows).spacing(8).into()
    }
}
