//! The account's YouTube Music history (`FEmusic_history` browse),
//! read from the raw page JSON with the tolerant row parser.
//!
//! `ytmapi-rs`'s typed history parser fails the whole page over one
//! row shape it does not know, so this walks the page itself: every
//! `musicShelfRenderer` in document order is one period (its title is
//! the header), each row goes through
//! [`crate::innertube::tolerant_row_to_track`] (deleted, greyed-out and
//! podcast rows drop out). Rows come newest first, one per song.

use crate::history::ServerHistoryEntry;
use crate::innertube::tolerant_row_to_track;

/// Parse a raw `FEmusic_history` browse response. Malformed JSON or an
/// unknown layout reads as an empty history, never an error: callers
/// keep what they had.
#[must_use]
pub fn parse_server_history(raw: &str) -> Vec<ServerHistoryEntry> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    let mut shelves = Vec::new();
    collect_shelves(&json, &mut shelves);
    let mut out = Vec::new();
    for shelf in shelves {
        let period = shelf
            .pointer("/title/runs/0/text")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string();
        let Some(rows) = shelf.get("contents").and_then(serde_json::Value::as_array) else {
            continue;
        };
        for row in rows {
            let Some(mut track) = tolerant_row_to_track(row) else {
                continue;
            };
            if track.is_video {
                if let Some(channel) = video_channel(row) {
                    track.artist = channel;
                }
            }
            out.push(ServerHistoryEntry {
                period: period.clone(),
                track,
            });
        }
    }
    out
}

/// Every `musicShelfRenderer` under `v`, in document order.
fn collect_shelves<'a>(v: &'a serde_json::Value, out: &mut Vec<&'a serde_json::Value>) {
    match v {
        serde_json::Value::Object(map) => {
            if let Some(shelf) = map.get("musicShelfRenderer") {
                out.push(shelf);
                return;
            }
            for child in map.values() {
                collect_shelves(child, out);
            }
        }
        serde_json::Value::Array(items) => {
            for child in items {
                collect_shelves(child, out);
            }
        }
        _ => {}
    }
}

/// A video row's byline is `channel · views`: the generic row parser
/// would join both as artists, so keep the linked runs (the channel or
/// artists) and fall back to the first run.
fn video_channel(row: &serde_json::Value) -> Option<String> {
    let runs = row
        .pointer(
            "/musicResponsiveListItemRenderer/flexColumns/1/musicResponsiveListItemFlexColumnRenderer/text/runs",
        )?
        .as_array()?;
    let linked: Vec<&str> = runs
        .iter()
        .filter(|r| r.get("navigationEndpoint").is_some())
        .filter_map(|r| r.get("text")?.as_str())
        .collect();
    if !linked.is_empty() {
        return Some(crate::innertube::join_names(linked.into_iter()));
    }
    runs.first()?
        .get("text")?
        .as_str()
        .map(str::to_string)
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song_row(id: &str, title: &str, artist: &str, album: &str, dur: &str) -> serde_json::Value {
        serde_json::json!({"musicResponsiveListItemRenderer": {
            "overlay": {"musicItemThumbnailOverlayRenderer": {"content": {"musicPlayButtonRenderer": {
                "playNavigationEndpoint": {"watchEndpoint": {"videoId": id,
                    "watchEndpointMusicSupportedConfigs": {"watchEndpointMusicConfig": {
                        "musicVideoType": "MUSIC_VIDEO_TYPE_ATV"}}}}}}}},
            "flexColumns": [
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": title}]}}},
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [
                    {"text": artist, "navigationEndpoint": {"browseEndpoint": {"browseId": "UCx"}}}]}}},
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [
                    {"text": album, "navigationEndpoint": {"browseEndpoint": {"browseId": "MPREb_alb"}}}]}}}
            ],
            "fixedColumns": [{"musicResponsiveListItemFixedColumnRenderer": {"text": {"runs": [{"text": dur}]}}}]
        }})
    }

    fn video_row(id: &str, title: &str, channel: &str, views: &str) -> serde_json::Value {
        serde_json::json!({"musicResponsiveListItemRenderer": {
            "overlay": {"musicItemThumbnailOverlayRenderer": {"content": {"musicPlayButtonRenderer": {
                "playNavigationEndpoint": {"watchEndpoint": {"videoId": id,
                    "watchEndpointMusicSupportedConfigs": {"watchEndpointMusicConfig": {
                        "musicVideoType": "MUSIC_VIDEO_TYPE_OMV"}}}}}}}},
            "flexColumns": [
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": title}]}}},
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [
                    {"text": channel, "navigationEndpoint": {"browseEndpoint": {"browseId": "UCq"}}},
                    {"text": " • "},
                    {"text": views}]}}}
            ],
            "fixedColumns": [{"musicResponsiveListItemFixedColumnRenderer": {"text": {"runs": [{"text": "1:02:26"}]}}}]
        }})
    }

    fn page(shelves: Vec<(&str, Vec<serde_json::Value>)>) -> String {
        let contents: Vec<serde_json::Value> = shelves
            .into_iter()
            .map(|(title, rows)| {
                serde_json::json!({"musicShelfRenderer": {
                    "title": {"runs": [{"text": title}]},
                    "contents": rows
                }})
            })
            .collect();
        serde_json::json!({"contents": {"singleColumnBrowseResultsRenderer": {"tabs": [
            {"tabRenderer": {"content": {"sectionListRenderer": {"contents": contents}}}}
        ]}}})
        .to_string()
    }

    #[test]
    fn reads_periods_in_order_with_their_rows() {
        let raw = page(vec![
            (
                "Hoy",
                vec![
                    song_row("aaa", "Spirit", "GIOVANNI", "Single", "3:35"),
                    video_row("kq", "Killer Queen", "Queen", "58 M de vistas"),
                ],
            ),
            (
                "Ayer",
                vec![song_row("bbb", "Auto Rojo", "Vilma Palma", "3980", "5:06")],
            ),
        ]);
        let got = parse_server_history(&raw);
        let rows: Vec<(&str, &str, &str)> = got
            .iter()
            .map(|e| {
                (
                    e.period.as_str(),
                    e.track.id.as_str(),
                    e.track.artist.as_str(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            vec![
                ("Hoy", "aaa", "GIOVANNI"),
                // The view count never reads as a second artist.
                ("Hoy", "kq", "Queen"),
                ("Ayer", "bbb", "Vilma Palma"),
            ]
        );
        assert_eq!(got[0].track.album.as_deref(), Some("Single"));
        assert_eq!(got[0].track.duration_secs, 215);
        assert!(got[1].track.is_video);
        assert_eq!(got[1].track.duration_secs, 3_746);
    }

    #[test]
    fn junk_reads_as_empty() {
        assert!(parse_server_history("not json").is_empty());
        assert!(parse_server_history("{}").is_empty());
        // A shelf whose rows are all broken drops them, not the page.
        let raw = page(vec![("Today", vec![serde_json::json!({"x": 1})])]);
        assert!(parse_server_history(&raw).is_empty());
    }
}
