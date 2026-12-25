//! Raw Innertube "info" reads: a song's credits (YouTube Music's
//! "View song credits", browse id `MPTC<videoId>`), an album page's
//! header facts and notes, and an artist page's About block (the
//! artist page itself is fetched by [`crate::raw_artist`], which calls
//! [`parse_artist_about`]). Same tolerant philosophy as the other raw
//! modules: missing pieces stay empty, nothing unknown is fatal.
//! Credits and notes are global, so the requests are anonymous.

use serde_json::Value;

use crate::models::{AboutText, AlbumAbout, ArtistAbout, CreditGroup, SongCredits};
use crate::raw_artist::{context, runs_text};
use crate::raw_browse::post_browse;

const INFO_TIMEOUT_SECS: u64 = 20;

/// Browse id of a song's credits dialog.
pub fn credits_browse_id(video_id: &str) -> String {
    format!("MPTC{video_id}")
}

/// A song's credits in the UI language (`hl`): roles come worded by
/// the server. Empty (never an error) when the song has none, which
/// is the usual case for music videos.
pub async fn raw_song_credits(video_id: &str, hl: &str) -> Result<SongCredits, String> {
    let body = serde_json::json!({
        "context": context(hl),
        "browseId": credits_browse_id(video_id),
    });
    let text = post_browse(&body, INFO_TIMEOUT_SECS).await?;
    Ok(parse_song_credits_json(&text))
}

/// An album page's header facts (`MPREb_...` browse id).
pub async fn raw_album_about(browse_id: &str, hl: &str) -> Result<AlbumAbout, String> {
    let body = serde_json::json!({
        "context": context(hl),
        "browseId": browse_id,
    });
    let text = post_browse(&body, INFO_TIMEOUT_SECS).await?;
    Ok(parse_album_about_json(&text))
}

/// Parse a credits answer (pure; fixtures and tests).
pub fn parse_song_credits_json(json: &str) -> SongCredits {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return SongCredits::default();
    };
    let sections = root
        .get("onResponseReceivedActions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|a| {
            a.pointer("/openPopupAction/popup/dismissableDialogRenderer/sections")
                .and_then(Value::as_array)
        })
        .flatten();
    let groups = sections
        .filter_map(|s| s.get("dismissableDialogContentSectionRenderer"))
        .filter_map(|s| {
            let role = s.pointer("/title/runs").map(runs_text)?;
            // One name per line (runs alternate names and "\n").
            let names: Vec<String> = s
                .pointer("/subtitle/runs")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|r| r.get("text").and_then(Value::as_str))
                .collect::<String>()
                .lines()
                .map(|n| n.replace('\u{a0}', " ").trim().to_string())
                .filter(|n| !n.is_empty())
                .collect();
            (!role.is_empty() && !names.is_empty()).then_some(CreditGroup { role, names })
        })
        .collect();
    SongCredits { groups }
}

/// Parse an album page's header (pure; fixtures and tests).
pub fn parse_album_about_json(json: &str) -> AlbumAbout {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return AlbumAbout::default();
    };
    let header = root
        .pointer("/contents/twoColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find_map(|c| c.get("musicResponsiveHeaderRenderer"))
        // Older layout: the header sits at the root.
        .or_else(|| root.pointer("/header/musicDetailHeaderRenderer"));
    let Some(header) = header else {
        return AlbumAbout::default();
    };
    let text_at = |path: &str| {
        header
            .pointer(path)
            .map(runs_text)
            .filter(|t| !t.is_empty())
    };
    AlbumAbout {
        title: text_at("/title/runs").unwrap_or_default(),
        artist: text_at("/straplineTextOne/runs").unwrap_or_default(),
        kind: text_at("/subtitle/runs").map(|t| t.replace(" • ", " · ")),
        stats: text_at("/secondSubtitle/runs").map(|t| t.replace(" • ", " · ")),
        description: header
            .pointer("/description/musicDescriptionShelfRenderer/description/runs")
            .or_else(|| header.pointer("/description/runs"))
            .and_then(about_text),
    }
}

/// An artist page's About block: the header's biography (or the About
/// shelf's), the shelf's lifetime views, the header's monthly audience.
pub(crate) fn parse_artist_about(root: &Value) -> ArtistAbout {
    let header = root.pointer("/header/musicImmersiveHeaderRenderer");
    let shelf = root
        .pointer("/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find_map(|c| c.get("musicDescriptionShelfRenderer"));
    let description = shelf
        .and_then(|s| s.pointer("/description/runs"))
        .and_then(about_text)
        .or_else(|| {
            header
                .and_then(|h| h.pointer("/description/runs"))
                .and_then(about_text)
        });
    let views = shelf
        .and_then(|s| s.pointer("/subheader/runs"))
        .map(runs_text)
        .filter(|t| !t.is_empty());
    let audience = header
        .and_then(|h| h.pointer("/monthlyListenerCount/runs"))
        .map(runs_text)
        .filter(|t| !t.is_empty());
    ArtistAbout {
        description,
        views,
        audience,
    }
}

/// Split description runs into prose and its source line. The server
/// ends the prose with a paragraph like "From Wikipedia (<link>) under
/// Creative Commons Attribution CC-BY-SA 3.0 (<link>)": link runs carry
/// shortened URLs ("https://en.wikipedia.org/wiki/Queen_(..."), so they
/// drop out of the line (with their parentheses) and the first link's
/// full URL becomes `source_url`. `None` when there is no prose.
pub fn about_text(runs: &Value) -> Option<AboutText> {
    let runs = runs.as_array()?;
    let link_of = |r: &Value| {
        r.pointer("/navigationEndpoint/urlEndpoint/url")
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let first_link = runs.iter().position(|r| link_of(r).is_some());
    let mut full = String::new();
    let mut link_at = None;
    for (i, r) in runs.iter().enumerate() {
        if Some(i) == first_link {
            link_at = Some(full.len());
        }
        if link_of(r).is_some() {
            // Placeholder, removed below with its parentheses.
            full.push('\u{1}');
            continue;
        }
        full.push_str(r.get("text").and_then(Value::as_str).unwrap_or(""));
    }
    let full = full.replace('\u{a0}', " ");
    // The source paragraph starts at the last blank line before the
    // first link, else at its line; a link inside a lone line stays
    // in the prose (there is no separate source line then).
    let split = link_at.and_then(|at| {
        let head = &full[..at];
        head.rfind("\n\n").or_else(|| head.rfind('\n'))
    });
    let (body, tail) = match split {
        Some(at) => (&full[..at], Some(&full[at..])),
        None => (full.as_str(), None),
    };
    let body = body.replace('\u{1}', "").trim().to_string();
    let attribution = tail
        .map(|t| {
            t.replace(" (\u{1})", "")
                .replace("(\u{1})", "")
                .replace('\u{1}', "")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|t| !t.is_empty());
    if body.is_empty() {
        return None;
    }
    Some(AboutText {
        body,
        attribution,
        source_url: first_link.and_then(|i| link_of(&runs[i])),
    })
}
