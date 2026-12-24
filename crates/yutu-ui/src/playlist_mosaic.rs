//! yutu-ui playlist_mosaic: library playlist covers drawn like YouTube
//! Music's, a 2x2 grid of the first four different album covers, or the
//! first song's cover alone when the list has fewer than four.

#[allow(unused_imports)]
use super::*;
use std::collections::HashSet;
use yutu_core::Track;

/// Tiles in a mosaic cover (2x2).
pub(crate) const MOSAIC_TILES: usize = 4;
/// Rows scanned for different covers: a long list of one album never
/// walks its whole length every frame.
const MOSAIC_SCAN: usize = 200;

impl AppState {
    /// Cover songs of a playlist in order (catalog copies when known,
    /// for fresher art): the first four songs whose album and cover
    /// both differ from the ones before them, or only the first song
    /// when fewer than four differ (YouTube Music draws one cover then).
    /// Empty for an empty list.
    pub(crate) fn mosaic_tracks(&self, tracks: &[Track]) -> Vec<Track> {
        let mut seen_album: HashSet<&str> = HashSet::new();
        let mut seen_art: HashSet<String> = HashSet::new();
        let mut picks: Vec<Track> = Vec::with_capacity(MOSAIC_TILES);
        for row in tracks.iter().take(MOSAIC_SCAN) {
            let t = self.catalog.get(&row.id).unwrap_or(row);
            let Some(art) = t.thumbnail_url.as_deref() else {
                continue;
            };
            // Same picture at another size is the same cover.
            let art = Self::row_art_url(art);
            if t.album_id
                .as_deref()
                .is_some_and(|a| seen_album.contains(a))
                || seen_art.contains(&art)
            {
                continue;
            }
            if let Some(a) = t.album_id.as_deref() {
                seen_album.insert(a);
            }
            seen_art.insert(art);
            picks.push(t.clone());
            if picks.len() == MOSAIC_TILES {
                return picks;
            }
        }
        let first = tracks
            .first()
            .map(|t| self.find_track(&t.id).unwrap_or_else(|| t.clone()));
        first.into_iter().collect()
    }

    /// Cover songs of a library playlist by id (see [`Self::mosaic_tracks`]).
    pub(crate) fn playlist_mosaic_tracks(&self, id: &str) -> Vec<Track> {
        self.find_playlist(id)
            .map(|p| self.mosaic_tracks(&p.tracks))
            .unwrap_or_default()
    }

    /// Art key for one cover at `display_px`: at hero sizes the large
    /// art once it is loaded, else the row art when that is (so a cover
    /// never sits on a placeholder while the large one is on its way),
    /// else the large one; below them the row raster.
    pub(crate) fn cover_tile_url(&self, t: &Track, display_px: f32) -> Option<String> {
        if display_px < Self::HIRES_MIN_PX {
            return self.art_url_for(t, display_px);
        }
        let hero = self.hero_art_for(t);
        if hero.as_deref().and_then(|u| self.art_handle(u)).is_some() {
            return hero;
        }
        self.art_url_for(t, 40.0)
            .filter(|u| self.art_handle(u).is_some())
            .or(hero)
    }

    /// Playlist cover from its rows at `size`: the 2x2 mosaic, the first
    /// song's cover, or the music placeholder (same fixed box always).
    pub(crate) fn mosaic_cover(&self, tracks: &[Track], size: f32) -> iced::Element<'_, Message> {
        let picks = self.mosaic_tracks(tracks);
        if picks.len() < MOSAIC_TILES {
            let url = picks.first().and_then(|t| self.cover_tile_url(t, size));
            return self.lazy_image(url.as_deref(), size);
        }
        self.mosaic_grid(&picks, size)
    }

    /// The 2x2 grid: tiles touch, only the outer corners round.
    fn mosaic_grid(&self, picks: &[Track], size: f32) -> iced::Element<'_, Message> {
        use iced::border::Radius;
        use iced::widget::{column, container, image, row};
        let half = size / 2.0;
        let r = tk().shape.art;
        let corner = |i: usize| -> Radius {
            let mut c = Radius::new(0.0);
            match i {
                0 => c.top_left = r,
                1 => c.top_right = r,
                2 => c.bottom_left = r,
                _ => c.bottom_right = r,
            }
            c
        };
        let tile = |i: usize| -> iced::Element<'_, Message> {
            let url = picks.get(i).and_then(|t| self.cover_tile_url(t, half));
            match url.and_then(|u| self.art_handle(&u)) {
                Some(handle) => image(handle)
                    .width(half)
                    .height(half)
                    .border_radius(corner(i))
                    .into(),
                // Missing tile: the art surface shows through.
                None => iced::widget::Space::new()
                    .width(iced::Length::Fixed(half))
                    .height(iced::Length::Fixed(half))
                    .into(),
            }
        };
        container(column![row![tile(0), tile(1)], row![tile(2), tile(3)]])
            .style(art_bg)
            .padding(0)
            .width(iced::Length::Fixed(size))
            .height(iced::Length::Fixed(size))
            .into()
    }
}
