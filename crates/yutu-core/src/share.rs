//! Public YouTube Music links for sharing (context menu "Copy link").
//!
//! Rules: every builder validates its id with the `security` charset
//! checks and returns `None` for anything that is not a real YouTube
//! id (local playlists, synthetic album routes, the Favorites list),
//! so the menu simply leaves the entry out instead of copying a dead
//! link.

use crate::security::{is_safe_server_id, is_valid_video_id};

/// Origin every share link points at.
pub const YTM_ORIGIN: &str = "https://music.youtube.com";

/// Song or music video: `watch?v=<video id>`.
#[must_use]
pub fn song_link(video_id: &str) -> Option<String> {
    is_valid_video_id(video_id).then(|| format!("{YTM_ORIGIN}/watch?v={video_id}"))
}

/// Album by browse id (`MPRE...`, opens the album page) or audio
/// playlist id (`OLAK5uy_...`, the id YouTube Music itself shares).
#[must_use]
pub fn album_link(id: &str) -> Option<String> {
    if !is_safe_server_id(id) {
        return None;
    }
    if id.starts_with("MPRE") {
        Some(format!("{YTM_ORIGIN}/browse/{id}"))
    } else if id.starts_with("OLAK5uy_") {
        Some(format!("{YTM_ORIGIN}/playlist?list={id}"))
    } else {
        None
    }
}

/// `id` when it is a real album browse id (`MPRE...`): the only kind
/// that opens an album page and links it. Uploads, synthetic routes and
/// empty ids give `None`.
#[must_use]
pub fn album_browse_id(id: &str) -> Option<String> {
    (is_safe_server_id(id) && id.starts_with("MPRE") && id.len() > 6).then(|| id.to_string())
}

/// Artist by channel id (`UC...`).
#[must_use]
pub fn artist_link(channel_id: &str) -> Option<String> {
    (is_safe_server_id(channel_id) && channel_id.starts_with("UC"))
        .then(|| format!("{YTM_ORIGIN}/channel/{channel_id}"))
}

/// Playlist by id: the `VL` browse prefix is dropped (`VLPL...` and
/// `PL...` share one link). Liked music (`LM`) is private to its owner
/// and app-local lists (`u<seq>` shells, `__favorites`) never reached
/// the server, so none of them gets a link.
#[must_use]
pub fn playlist_link(id: &str) -> Option<String> {
    let id = id.strip_prefix("VL").unwrap_or(id);
    let local_shell = id
        .strip_prefix('u')
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()));
    if !is_safe_server_id(id) || id.len() < 6 || id == "LM" || id.starts_with('_') || local_shell {
        return None;
    }
    Some(format!("{YTM_ORIGIN}/playlist?list={id}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn song_links_need_a_real_video_id() {
        assert_eq!(
            song_link("dQw4w9WgXcQ").as_deref(),
            Some("https://music.youtube.com/watch?v=dQw4w9WgXcQ")
        );
        assert_eq!(song_link("m1"), None);
        assert_eq!(song_link("dQw4w9WgXc&"), None);
    }

    #[test]
    fn album_links_cover_browse_and_audio_playlist_ids() {
        assert_eq!(
            album_link("MPREb_abc123").as_deref(),
            Some("https://music.youtube.com/browse/MPREb_abc123")
        );
        assert_eq!(
            album_link("OLAK5uy_xyz").as_deref(),
            Some("https://music.youtube.com/playlist?list=OLAK5uy_xyz")
        );
        // Synthetic `ax-` routes and junk never become links.
        assert_eq!(album_link("ax-Title\u{1f}Artist"), None);
        assert_eq!(album_link("MPRE/evil"), None);
        assert_eq!(album_link("al1"), None);
    }

    #[test]
    fn artist_links_need_a_channel_id() {
        assert_eq!(
            artist_link("UCabc_-1").as_deref(),
            Some("https://music.youtube.com/channel/UCabc_-1")
        );
        assert_eq!(artist_link("Some Artist"), None);
        assert_eq!(artist_link("ar1"), None);
    }

    #[test]
    fn playlist_links_drop_vl_and_skip_private_or_local() {
        assert_eq!(
            playlist_link("VLPLabc123").as_deref(),
            Some("https://music.youtube.com/playlist?list=PLabc123")
        );
        assert_eq!(
            playlist_link("RDCLAK5uy_abc").as_deref(),
            Some("https://music.youtube.com/playlist?list=RDCLAK5uy_abc")
        );
        assert_eq!(playlist_link("LM"), None);
        assert_eq!(playlist_link("VLLM"), None);
        assert_eq!(playlist_link("u12"), None);
        assert_eq!(playlist_link("u1234567"), None);
        assert_eq!(playlist_link("__favorites"), None);
        assert_eq!(playlist_link("PL evil"), None);
    }
}
