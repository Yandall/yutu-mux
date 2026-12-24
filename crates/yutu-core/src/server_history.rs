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
use crate::raw_search::SearchAuth;

/// A hung history page fails instead of keeping the page on its skeleton.
const HISTORY_TIMEOUT_SECS: u64 = 25;

/// The viewer's clock as YouTube reads it: the web client sends both
/// with every request, and the server buckets history into "Today" /
/// "Yesterday" by them. Without them it uses its own default zone, so
/// plays from early in the local day came back under "Yesterday".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientClock {
    /// Local UTC offset in minutes (east positive, `-300` for UTC-5).
    pub utc_offset_minutes: i32,
    /// IANA zone name (`America/Bogota`) when the system knows it.
    pub time_zone: Option<String>,
}

/// The browse request body: the web context with the viewer's clock.
#[must_use]
pub fn history_request_body(clock: &ClientClock) -> serde_json::Value {
    let mut context = crate::innertube::web_context();
    if let Some(client) = context.get_mut("client").and_then(|c| c.as_object_mut()) {
        client.insert("utcOffsetMinutes".into(), clock.utc_offset_minutes.into());
        if let Some(tz) = clock.time_zone.as_deref().filter(|t| !t.is_empty()) {
            client.insert("timeZone".into(), tz.into());
        }
    }
    serde_json::json!({ "context": context, "browseId": "FEmusic_history" })
}

/// The account's YouTube Music history, bucketed on the viewer's clock
/// (first page: what the website shows before scrolling). Signed-in
/// only: an anonymous or refused session is an error, never an
/// anonymous retry (that would read as an empty history).
pub async fn fetch_server_history(
    auth: &SearchAuth,
    clock: &ClientClock,
) -> Result<Vec<ServerHistoryEntry>, String> {
    if !auth.authed() {
        return Err("history requires a signed-in session".into());
    }
    let body = history_request_body(clock);
    let raw = crate::raw_browse::post_browse_as(&body, auth, HISTORY_TIMEOUT_SECS)
        .await
        .map_err(crate::raw_browse::BrowseFail::message)?;
    Ok(parse_server_history(&raw))
}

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
    fn request_carries_the_viewer_clock() {
        let body = history_request_body(&ClientClock {
            utc_offset_minutes: -300,
            time_zone: Some("America/Bogota".into()),
        });
        assert_eq!(body["browseId"], "FEmusic_history");
        assert_eq!(body["context"]["client"]["clientName"], "WEB_REMIX");
        assert_eq!(body["context"]["client"]["utcOffsetMinutes"], -300);
        assert_eq!(body["context"]["client"]["timeZone"], "America/Bogota");
        // No zone name: the offset alone, no empty field.
        let body = history_request_body(&ClientClock {
            utc_offset_minutes: 540,
            time_zone: None,
        });
        assert_eq!(body["context"]["client"]["utcOffsetMinutes"], 540);
        assert!(body["context"]["client"].get("timeZone").is_none());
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
