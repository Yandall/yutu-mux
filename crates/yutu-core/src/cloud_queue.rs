//! The account's synced queue: what YouTube Music's own apps show when
//! you open them after listening on another device.
//!
//! Same requests as the web player:
//! - Read: `next` with `WATCH_NEXT_TYPE_GET_QUEUE` answers the queue
//!   played last, its current song and position, when it was played and
//!   where ([`fetch_cloud_queue`]).
//! - Write: `next` for one song starts a queue and answers a context
//!   token; `music/get_queue` with that token appends songs and names
//!   the queue (`QP...`) ([`push_cloud_queue`]).
//! - A pushed queue stays invisible until a play is reported from it
//!   (`play_report::start_play` with its id): that play also sets the
//!   current song, and its listening time the position.
//!
//! Signed-in only. Songs YouTube Music will not queue (blocked, plain
//! videos) are dropped by the server.

use serde_json::Value;

use crate::innertube::{
    has_explicit_badge, join_names, parse_duration_secs, pick_raw_thumbs, web_context,
};
use crate::models::Track;
use crate::raw_browse::post_json_as;
use crate::raw_search::SearchAuth;

const NEXT_URL: &str = "https://music.youtube.com/youtubei/v1/next?alt=json&prettyPrint=false&key=AIzaSyC9XL3ZjWddXya6X74dJoCTL-WEYFDNX30";
const GET_QUEUE_URL: &str = "https://music.youtube.com/youtubei/v1/music/get_queue?alt=json&prettyPrint=false&key=AIzaSyC9XL3ZjWddXya6X74dJoCTL-WEYFDNX30";

const TIMEOUT_SECS: u64 = 20;

/// Songs appended per request.
const PUSH_BATCH: usize = 50;

/// Pages read past the first (about 50 songs each).
const MAX_PAGES: usize = 6;

/// The account's queue as another device left it.
#[derive(Debug, Clone, PartialEq)]
pub struct CloudQueue {
    pub tracks: Vec<Track>,
    /// Current song (index into `tracks`).
    pub index: usize,
    /// Where the current song was left.
    pub position_secs: f64,
    /// When it was last played (unix secs, 0 when not told).
    pub played_at: i64,
    /// What it plays from, as YouTube Music names it ("My Mix").
    pub source: Option<String>,
}

/// A queue this app wrote to the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushedQueue {
    /// Its id (`QP...`): plays reported with it make it current.
    pub list: String,
    /// Context token for later appends.
    context: String,
}

impl PushedQueue {
    /// Test fixture: no request ever made it.
    #[doc(hidden)]
    #[must_use]
    pub fn for_tests(list: &str) -> Self {
        Self {
            list: list.into(),
            context: String::new(),
        }
    }
}

/// The queue the account played last, or `None` when it has none or it
/// was last played at `since` (unix secs) or before: nothing new costs
/// one request, however long the queue.
pub async fn fetch_cloud_queue(
    since: i64,
    auth: &SearchAuth,
) -> Result<Option<CloudQueue>, String> {
    if !auth.authed() {
        return Err("not signed in".into());
    }
    let body = serde_json::json!({
        "context": web_context(),
        "watchNextType": "WATCH_NEXT_TYPE_GET_QUEUE",
    });
    let page = post(NEXT_URL, &body, auth).await?;
    let Some(mut queue) = parse_cloud_queue(&page).filter(|q| q.played_at > since) else {
        return Ok(None);
    };
    let mut token = panel(&page).and_then(continuation);
    for _ in 0..MAX_PAGES {
        let Some(next) = token.take() else { break };
        let body = serde_json::json!({ "context": web_context(), "continuation": next });
        // The first page is already worth showing: a failed one ends it.
        let Ok(page) = post(NEXT_URL, &body, auth).await else {
            break;
        };
        let Some(more) = page.pointer("/continuationContents/playlistPanelContinuation") else {
            break;
        };
        let current = queue.tracks[queue.index].id.clone();
        queue.tracks.extend(more_tracks(more, &current));
        token = continuation(more);
    }
    Ok(Some(queue))
}

/// Write `ids` to the account as a new queue, in order. `None` when the
/// server names no queue (a single song: there is nothing to continue).
pub async fn push_cloud_queue(
    ids: &[String],
    auth: &SearchAuth,
) -> Result<Option<PushedQueue>, String> {
    if !auth.authed() {
        return Err("not signed in".into());
    }
    let Some((first, rest)) = ids.split_first() else {
        return Ok(None);
    };
    let body = serde_json::json!({
        "context": web_context(),
        "videoId": first,
        "enablePersistentPlaylistPanel": true,
        "isAudioOnly": true,
        "tunerSettingValue": "AUTOMIX_SETTING_NORMAL",
    });
    let started = post(NEXT_URL, &body, auth).await?;
    let mut queue = PushedQueue {
        list: String::new(),
        context: context_token(&started).ok_or("no queue context in the reply")?,
    };
    append_cloud_queue(&mut queue, rest, auth).await?;
    Ok((!queue.list.is_empty()).then_some(queue))
}

/// Append `ids` to a queue written before.
pub async fn append_cloud_queue(
    queue: &mut PushedQueue,
    ids: &[String],
    auth: &SearchAuth,
) -> Result<(), String> {
    for chunk in ids.chunks(PUSH_BATCH) {
        let body = serde_json::json!({
            "context": web_context(),
            "videoIds": chunk,
            "queueContextParams": queue.context,
            "queueInsertPosition": "INSERT_AT_END",
        });
        let reply = post(GET_QUEUE_URL, &body, auth).await?;
        if let Some(token) = context_token(&reply) {
            queue.context = token;
        }
        if queue.list.is_empty() {
            queue.list = queue_list(&reply).unwrap_or_default();
        }
    }
    Ok(())
}

async fn post(url: &str, body: &Value, auth: &SearchAuth) -> Result<Value, String> {
    let raw = post_json_as(url, body, auth, TIMEOUT_SECS)
        .await
        .map_err(crate::raw_browse::BrowseFail::message)?;
    serde_json::from_str(&raw).map_err(|e| format!("queue body: {e}"))
}

fn context_token(reply: &Value) -> Option<String> {
    reply
        .get("queueContextParams")?
        .as_str()
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

/// The written queue's id, from the rows an append answers.
fn queue_list(reply: &Value) -> Option<String> {
    reply
        .get("queueDatas")?
        .as_array()?
        .iter()
        .filter_map(|d| panel_row(d.get("content")?))
        .filter_map(|r| {
            r.pointer("/navigationEndpoint/watchEndpoint/playlistId")?
                .as_str()
        })
        .find(|id| id.starts_with("QP"))
        .map(str::to_string)
}

/// Parse a `WATCH_NEXT_TYPE_GET_QUEUE` reply (first page). `None` when
/// the account has no queue or the layout is unknown.
#[must_use]
pub fn parse_cloud_queue(page: &Value) -> Option<CloudQueue> {
    let queue = music_queue(page)?;
    let mut tracks = Vec::new();
    let mut index = None;
    for row in rows(panel(page)?) {
        let selected = row.get("selected").and_then(Value::as_bool) == Some(true);
        if let Some(track) = row_track(row) {
            if selected && index.is_none() {
                index = Some(tracks.len());
            }
            tracks.push(track);
        }
    }
    if tracks.is_empty() {
        return None;
    }
    let position_secs = page
        .pointer("/currentVideoEndpoint/watchEndpoint/startTimeSeconds")
        .and_then(Value::as_f64)
        // It belongs to the current song: none found, no position.
        .filter(|_| index.is_some())
        .unwrap_or(0.0);
    let played_at = queue
        .pointer("/musicQueueConfig/musicQueueRestorationInfo/lastWatchTimestamp/seconds")
        .and_then(|s| s.as_i64().or_else(|| s.as_str()?.parse().ok()))
        .unwrap_or(0);
    let source = queue
        .pointer("/header/musicQueueHeaderRenderer/subtitle/runs/0/text")
        .and_then(Value::as_str)
        // What every hand-made queue is called.
        .filter(|s| !s.is_empty() && *s != "Queue")
        .map(str::to_string);
    Some(CloudQueue {
        tracks,
        index: index.unwrap_or(0),
        position_secs,
        played_at,
        source,
    })
}

fn music_queue(page: &Value) -> Option<&Value> {
    page.pointer(
        "/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs/0/tabRenderer/content/musicQueueRenderer",
    )
}

fn panel(page: &Value) -> Option<&Value> {
    music_queue(page)?.pointer("/content/playlistPanelRenderer")
}

/// Token of the panel's next page. A radio's endless tail
/// (`nextRadioContinuationData`) is not part of the queue.
fn continuation(panel: &Value) -> Option<String> {
    panel
        .get("continuations")?
        .as_array()?
        .iter()
        .find_map(|c| c.pointer("/nextContinuationData/continuation")?.as_str())
        .map(str::to_string)
}

fn rows(panel: &Value) -> impl Iterator<Item = &Value> {
    panel
        .get("contents")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(panel_row)
}

/// Songs of a further page. Each one opens with the current song again:
/// that row is not another entry.
fn more_tracks(panel: &Value, current: &str) -> Vec<Track> {
    let mut tracks: Vec<Track> = rows(panel).filter_map(row_track).collect();
    if tracks.first().is_some_and(|t| t.id == current) {
        tracks.remove(0);
    }
    tracks
}

/// A panel row, bare or wrapped with its music video counterpart (the
/// primary one is what was queued).
fn panel_row(item: &Value) -> Option<&Value> {
    item.get("playlistPanelVideoRenderer").or_else(|| {
        item.pointer(
            "/playlistPanelVideoWrapperRenderer/primaryRenderer/playlistPanelVideoRenderer",
        )
    })
}

/// One row as a [`Track`]. Rows that cannot play here are dropped.
fn row_track(row: &Value) -> Option<Track> {
    if row.get("unplayableText").is_some() {
        return None;
    }
    let text = |v: &Value| v.get("text").and_then(Value::as_str).map(str::to_string);
    let id = row.get("videoId")?.as_str()?.to_string();
    let title = text(row.pointer("/title/runs/0")?).filter(|t| !t.is_empty())?;
    let byline: &[Value] = row
        .pointer("/longBylineText/runs")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice);
    let browse_id = |run: &Value| {
        run.pointer("/navigationEndpoint/browseEndpoint/browseId")
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    // `artist & artist • album • year`: albums link to `MPRE...`,
    // artists to their channel; an unlinked artist leads the line.
    let album_run = byline.iter().find_map(|run| {
        let id = crate::share::album_browse_id(&browse_id(run)?)?;
        Some((text(run)?, id))
    });
    let artists: Vec<&str> = byline
        .iter()
        .filter(|run| browse_id(run).is_some_and(|id| !id.starts_with("MPRE")))
        .filter_map(|run| run.get("text")?.as_str())
        .collect();
    let artist = if artists.is_empty() {
        byline.first().and_then(text).unwrap_or_default()
    } else {
        join_names(artists.into_iter())
    };
    let (thumbnail_url, thumbnail_large_url) =
        pick_raw_thumbs(row.pointer("/thumbnail/thumbnails"));
    let (album, album_id) = album_run.unzip();
    let kind = row
        .pointer("/navigationEndpoint/watchEndpoint/watchEndpointMusicSupportedConfigs/watchEndpointMusicConfig/musicVideoType")
        .and_then(Value::as_str);
    Some(Track {
        id,
        title,
        artist,
        album,
        album_id,
        duration_secs: row
            .pointer("/lengthText/runs/0/text")
            .and_then(Value::as_str)
            .map_or(0, parse_duration_secs),
        thumbnail_url,
        thumbnail_large_url,
        plays: None,
        is_video: kind.is_some_and(|k| k != "MUSIC_VIDEO_TYPE_ATV"),
        explicit: has_explicit_badge(row),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(id: &str, title: &str, selected: bool) -> Value {
        json!({"playlistPanelVideoRenderer": {
            "videoId": id,
            "selected": selected,
            "title": {"runs": [{"text": title}]},
            "longBylineText": {"runs": [
                {"text": "Ana", "navigationEndpoint": {"browseEndpoint": {"browseId": "UCana"}}},
                {"text": " & "},
                {"text": "Bo", "navigationEndpoint": {"browseEndpoint": {"browseId": "UCbo"}}},
                {"text": " • "},
                {"text": "Records", "navigationEndpoint": {"browseEndpoint": {"browseId": "MPREb_abcdef"}}},
                {"text": " • "},
                {"text": "2020"}]},
            "lengthText": {"runs": [{"text": "3:35"}]},
            "thumbnail": {"thumbnails": [{"url": "https://t/s", "width": 60}, {"url": "https://t/l", "width": 544}]},
            "badges": [{"musicInlineBadgeRenderer": {"icon": {"iconType": "MUSIC_EXPLICIT_BADGE"}}}],
            "navigationEndpoint": {"watchEndpoint": {"playlistId": "QPxyz",
                "watchEndpointMusicSupportedConfigs": {"watchEndpointMusicConfig": {"musicVideoType": "MUSIC_VIDEO_TYPE_ATV"}}}}
        }})
    }

    fn page(contents: Vec<Value>, start: Value) -> Value {
        json!({
            "contents": {"singleColumnMusicWatchNextResultsRenderer": {"tabbedRenderer": {
                "watchNextTabbedResultsRenderer": {"tabs": [{"tabRenderer": {"content": {"musicQueueRenderer": {
                    "content": {"playlistPanelRenderer": {
                        "contents": contents,
                        "continuations": [
                            {"nextRadioContinuationData": {"continuation": "radio"}},
                            {"nextContinuationData": {"continuation": "more"}}]}},
                    "header": {"musicQueueHeaderRenderer": {"subtitle": {"runs": [{"text": "My Mix"}]}}},
                    "musicQueueConfig": {"musicQueueRestorationInfo": {"lastWatchTimestamp": {"seconds": "1798647284"}}}
                }}}}]}}}},
            "currentVideoEndpoint": {"watchEndpoint": {"videoId": "b", "startTimeSeconds": start}}
        })
    }

    #[test]
    fn reads_rows_current_song_position_and_time() {
        let wrapped = json!({"playlistPanelVideoWrapperRenderer": {
            "primaryRenderer": row("b", "Two", true),
            "counterpart": [{"counterpartRenderer": row("video", "Two (video)", true)}]}});
        let blocked = json!({"playlistPanelVideoRenderer": {
            "videoId": "x", "title": {"runs": [{"text": "Gone"}]}, "unplayableText": {"runs": []}}});
        let page = page(vec![row("a", "One", false), blocked, wrapped], json!(29));
        let q = parse_cloud_queue(&page).expect("a queue");
        let ids: Vec<&str> = q.tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"], "the queued version, never its counterpart");
        assert_eq!(
            q.index, 1,
            "the blocked row does not shift the current song"
        );
        assert_eq!(q.position_secs, 29.0);
        assert_eq!(q.played_at, 1_798_647_284);
        assert_eq!(q.source.as_deref(), Some("My Mix"));
        let t = &q.tracks[0];
        assert_eq!((t.title.as_str(), t.artist.as_str()), ("One", "Ana, Bo"));
        assert_eq!(t.album.as_deref(), Some("Records"));
        assert_eq!(t.album_id.as_deref(), Some("MPREb_abcdef"));
        assert_eq!(t.duration_secs, 215);
        assert_eq!(t.thumbnail_large_url.as_deref(), Some("https://t/l"));
        assert!(t.explicit && !t.is_video);
        assert_eq!(
            panel(&page).and_then(continuation).as_deref(),
            Some("more"),
            "never a radio's endless tail"
        );
    }

    #[test]
    fn a_dropped_current_song_keeps_no_position() {
        let blocked = json!({"playlistPanelVideoRenderer": {
            "videoId": "b", "selected": true, "title": {"runs": [{"text": "Gone"}]}, "unplayableText": {"runs": []}}});
        let q = parse_cloud_queue(&page(vec![blocked, row("a", "One", false)], json!(90)))
            .expect("a queue");
        assert_eq!((q.index, q.position_secs), (0, 0.0));
    }

    #[test]
    fn further_pages_do_not_repeat_the_current_song() {
        let ids = |rows: Vec<Value>| -> Vec<String> {
            more_tracks(&json!({ "contents": rows }), "a")
                .into_iter()
                .map(|t| t.id)
                .collect()
        };
        assert_eq!(
            ids(vec![row("a", "One", true), row("c", "Three", false)]),
            ["c"]
        );
        // Queued twice on purpose: only the page's opening row goes.
        assert_eq!(
            ids(vec![row("c", "Three", false), row("a", "One", false)]),
            ["c", "a"]
        );
    }

    #[test]
    fn no_queue_or_junk_reads_as_none() {
        assert!(parse_cloud_queue(&json!({})).is_none());
        assert!(parse_cloud_queue(&page(vec![], json!(null))).is_none());
    }

    #[test]
    fn an_append_reply_names_the_queue() {
        let reply = json!({"queueContextParams": "tok", "queueDatas": [{"content": row("a", "One", false)}]});
        assert_eq!(queue_list(&reply).as_deref(), Some("QPxyz"));
        assert_eq!(context_token(&reply).as_deref(), Some("tok"));
        assert_eq!(queue_list(&json!({"queueDatas": []})), None);
    }

    #[tokio::test]
    async fn anonymous_sessions_send_nothing() {
        let auth = SearchAuth::anonymous();
        assert!(fetch_cloud_queue(0, &auth).await.is_err());
        assert!(push_cloud_queue(&["dQw4w9WgXcQ".into()], &auth)
            .await
            .is_err());
    }
}
