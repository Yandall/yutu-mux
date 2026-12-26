//! Raw Innertube reads behind the Now Playing tabs: the player page's
//! `next` answer (which tabs a song has: comments token, Related
//! browse id), a page of comments (a `next` continuation) and the
//! Related page (browse `MPTRt_...`: "You might also like", similar
//! artists, other versions, more from the artist). Anonymous: all of
//! it is global. Same tolerant philosophy as the other raw modules:
//! unknown shapes read as empty, never as errors.

use std::collections::HashMap;

use serde_json::Value;

use crate::models::{Comment, CommentsPage, HomeShelf, WatchTabs};
use crate::raw_artist::{context, runs_text};
use crate::raw_browse::{post_browse, post_json_as};
use crate::raw_search::SearchAuth;

const NEXT_URL: &str = "https://music.youtube.com/youtubei/v1/next?alt=json&prettyPrint=false&key=AIzaSyC9XL3ZjWddXya6X74dJoCTL-WEYFDNX30";
const WATCH_TIMEOUT_SECS: u64 = 20;

const TABS: &str = "/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs";

async fn post_next(body: &Value) -> Result<String, String> {
    post_json_as(NEXT_URL, body, &SearchAuth::anonymous(), WATCH_TIMEOUT_SECS)
        .await
        .map_err(|e| e.message())
}

/// Which tabs YouTube Music's player page has for `video_id`.
pub async fn raw_watch_tabs(video_id: &str, hl: &str) -> Result<WatchTabs, String> {
    let body = serde_json::json!({
        "context": context(hl),
        "videoId": video_id,
        "isAudioOnly": true,
    });
    Ok(parse_watch_tabs(&post_next(&body).await?))
}

/// A page of comments behind `token` (the first from
/// [`WatchTabs::comments`], later ones from [`CommentsPage::more`]).
pub async fn raw_comments(token: &str, hl: &str) -> Result<CommentsPage, String> {
    let body = serde_json::json!({
        "context": context(hl),
        "continuation": token,
    });
    Ok(parse_comments(&post_next(&body).await?))
}

/// The Related page's shelves (`browse_id` from
/// [`WatchTabs::related`]). Empty when the song has none.
pub async fn raw_related(browse_id: &str, hl: &str) -> Result<Vec<HomeShelf>, String> {
    let body = serde_json::json!({
        "context": context(hl),
        "browseId": browse_id,
    });
    Ok(parse_related(
        &post_browse(&body, WATCH_TIMEOUT_SECS).await?,
    ))
}

/// Parse a `next` answer's tabs (pure; tests). Tabs are told apart by
/// what they hold, not by their (localized) titles: Related browses a
/// `MPTRt` page, Comments carries a reload continuation. A Comments
/// tab marked unselectable has nothing to show.
pub fn parse_watch_tabs(json: &str) -> WatchTabs {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return WatchTabs::default();
    };
    let mut out = WatchTabs::default();
    for tab in root
        .pointer(TABS)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| t.get("tabRenderer"))
    {
        let unselectable = tab
            .get("unselectable")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(id) = tab
            .pointer("/endpoint/browseEndpoint/browseId")
            .and_then(Value::as_str)
            .filter(|id| id.starts_with("MPTR"))
        {
            if !unselectable {
                out.related = Some(id.to_string());
            }
            continue;
        }
        let token = tab
            .pointer(
                "/content/sectionListRenderer/continuations/0/reloadContinuationData/continuation",
            )
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty());
        // The Up next tab holds the queue panel, never this reload.
        if let Some(token) = token {
            if !unselectable {
                out.comments = Some(token.to_string());
            }
        }
    }
    out
}

/// Parse a comments continuation (pure; tests). Threads come in
/// screen order as view models keyed into
/// `frameworkUpdates.entityBatchUpdate.mutations`, where the text,
/// author and counts live.
pub fn parse_comments(json: &str) -> CommentsPage {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return CommentsPage::default();
    };
    let entities: HashMap<&str, &Value> = root
        .pointer("/frameworkUpdates/entityBatchUpdate/mutations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let key = m.get("entityKey")?.as_str()?;
            let payload = m.pointer("/payload/commentEntityPayload")?;
            Some((key, payload))
        })
        .collect();
    let items = root
        .get("onResponseReceivedEndpoints")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| {
            e.pointer("/reloadContinuationItemsCommand/continuationItems")
                .or_else(|| e.pointer("/appendContinuationItemsAction/continuationItems"))
                .and_then(Value::as_array)
        })
        .flatten();
    let mut page = CommentsPage::default();
    for item in items {
        if let Some(header) = item.get("commentsHeaderRenderer") {
            page.count = header
                .pointer("/countText/runs")
                .map(runs_text)
                .filter(|c| !c.trim().is_empty());
        } else if let Some(thread) = item.get("commentThreadRenderer") {
            let model = thread.pointer("/commentViewModel/commentViewModel");
            let entity = model
                .and_then(|m| m.get("commentKey"))
                .and_then(Value::as_str)
                .and_then(|k| entities.get(k));
            let pinned = model
                .and_then(|m| m.get("pinnedText"))
                .and_then(Value::as_str)
                .filter(|p| !p.is_empty())
                .map(str::to_string);
            if let Some(mut c) = entity.and_then(|e| parse_comment(e)) {
                c.pinned = pinned;
                page.comments.push(c);
            }
        } else if let Some(token) = item
            .pointer("/continuationItemRenderer/continuationEndpoint/continuationCommand/token")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
        {
            page.more = Some(token.to_string());
        }
    }
    page
}

/// One comment entity. Comments without text are skipped.
fn parse_comment(entity: &Value) -> Option<Comment> {
    let props = entity.get("properties")?;
    let text = props
        .pointer("/content/content")
        .and_then(Value::as_str)?
        .trim()
        .to_string();
    if text.is_empty() {
        return None;
    }
    let s = |v: Option<&Value>| {
        v.and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    // Counts read "0" or "" when there are none.
    let count = |v: Option<&Value>| s(v).filter(|c| c != "0");
    let author = entity.get("author");
    Some(Comment {
        id: s(props.get("commentId")).unwrap_or_default(),
        author: s(author.and_then(|a| a.get("displayName"))).unwrap_or_default(),
        avatar_url: s(author.and_then(|a| a.get("avatarThumbnailUrl"))),
        text,
        published: s(props.get("publishedTime")).unwrap_or_default(),
        likes: count(entity.pointer("/toolbar/likeCountNotliked")),
        replies: count(entity.pointer("/toolbar/replyCount")),
        pinned: None,
        by_creator: author
            .and_then(|a| a.get("isCreator"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

/// Parse a Related page (pure; tests): its carousels as shelves
/// (the home feed's parse), the description shelf and anything the
/// app cannot open drop out.
pub fn parse_related(json: &str) -> Vec<HomeShelf> {
    let Ok(root) = serde_json::from_str::<Value>(json) else {
        return Vec::new();
    };
    root.pointer("/contents/sectionListRenderer/contents")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(crate::raw_home::parse_section)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tabs_json(comments: Value) -> String {
        serde_json::json!({
            "contents": { "singleColumnMusicWatchNextResultsRenderer": { "tabbedRenderer": {
                "watchNextTabbedResultsRenderer": { "tabs": [
                    { "tabRenderer": { "title": "Up next", "content": { "musicQueueRenderer": {} } } },
                    { "tabRenderer": { "title": "Lyrics", "unselectable": true, "endpoint": {
                        "browseEndpoint": { "browseId": "MPLYt_abc" } } } },
                    comments,
                    { "tabRenderer": { "title": "Related", "endpoint": {
                        "browseEndpoint": { "browseId": "MPTRt_abc" } } } },
                ] }
            } } }
        })
        .to_string()
    }

    #[test]
    fn watch_tabs_find_comments_and_related() {
        let json = tabs_json(serde_json::json!({ "tabRenderer": { "title": "Comentarios",
            "content": { "sectionListRenderer": { "continuations": [
                { "reloadContinuationData": { "continuation": "TOKEN" } } ] } } } }));
        let tabs = parse_watch_tabs(&json);
        assert_eq!(tabs.comments.as_deref(), Some("TOKEN"));
        assert_eq!(tabs.related.as_deref(), Some("MPTRt_abc"));
    }

    #[test]
    fn unselectable_comments_tab_means_none() {
        let json = tabs_json(serde_json::json!({ "tabRenderer": { "title": "Comments",
            "unselectable": true,
            "content": { "sectionListRenderer": { "continuations": [
                { "reloadContinuationData": { "continuation": "TOKEN" } } ] } } } }));
        let tabs = parse_watch_tabs(&json);
        assert_eq!(tabs.comments, None);
        assert_eq!(tabs.related.as_deref(), Some("MPTRt_abc"));
        assert_eq!(parse_watch_tabs("not json"), WatchTabs::default());
    }

    #[test]
    fn comments_read_in_thread_order_with_counts() {
        let thread = |key: &str, pinned: Option<&str>| {
            let mut vm = serde_json::json!({ "commentKey": key });
            if let Some(p) = pinned {
                vm["pinnedText"] = Value::String(p.into());
            }
            serde_json::json!({ "commentThreadRenderer": {
                "commentViewModel": { "commentViewModel": vm } } })
        };
        let entity = |key: &str, text: &str, likes: &str, replies: &str| {
            serde_json::json!({ "entityKey": key, "payload": { "commentEntityPayload": {
                "properties": { "commentId": format!("id-{key}"),
                    "content": { "content": text }, "publishedTime": "2 years ago" },
                "author": { "displayName": "@someone", "avatarThumbnailUrl": "https://a/x.jpg",
                    "isCreator": key == "k2" },
                "toolbar": { "likeCountNotliked": likes, "replyCount": replies } } } })
        };
        let json = serde_json::json!({
            "onResponseReceivedEndpoints": [
                { "reloadContinuationItemsCommand": { "continuationItems": [
                    { "commentsHeaderRenderer": { "countText": { "runs": [
                        { "text": "810" }, { "text": " Comments" } ] } } } ] } },
                { "reloadContinuationItemsCommand": { "continuationItems": [
                    thread("k2", Some("Pinned by @artist")),
                    thread("k1", None),
                    thread("missing", None),
                    { "continuationItemRenderer": { "continuationEndpoint": {
                        "continuationCommand": { "token": "MORE" } } } },
                ] } },
            ],
            "frameworkUpdates": { "entityBatchUpdate": { "mutations": [
                entity("k1", "first", "0", ""),
                entity("k2", "  pinned one  ", "1.2K", "10"),
                { "entityKey": "other", "payload": { "booleanEntity": {} } },
            ] } },
        })
        .to_string();
        let page = parse_comments(&json);
        assert_eq!(page.count.as_deref(), Some("810 Comments"));
        assert_eq!(page.more.as_deref(), Some("MORE"));
        assert_eq!(page.comments.len(), 2);
        let pinned = &page.comments[0];
        assert_eq!(pinned.text, "pinned one");
        assert_eq!(pinned.pinned.as_deref(), Some("Pinned by @artist"));
        assert_eq!(pinned.likes.as_deref(), Some("1.2K"));
        assert_eq!(pinned.replies.as_deref(), Some("10"));
        assert!(pinned.by_creator);
        let plain = &page.comments[1];
        assert_eq!(plain.id, "id-k1");
        assert_eq!(plain.likes, None);
        assert_eq!(plain.replies, None);
        assert_eq!(plain.published, "2 years ago");
        assert_eq!(parse_comments("{}"), CommentsPage::default());
    }

    #[test]
    fn related_keeps_carousels_only() {
        let json = serde_json::json!({ "contents": { "sectionListRenderer": { "contents": [
            { "musicCarouselShelfRenderer": {
                "header": { "musicCarouselShelfBasicHeaderRenderer": {
                    "title": { "runs": [{ "text": "You might also like" }] } } },
                "contents": [ { "musicResponsiveListItemRenderer": {
                    "playlistItemData": { "videoId": "abc" },
                    "flexColumns": [
                        { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Song" }] } } },
                        { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Vaundy" }] } } }
                    ] } } ] } },
            { "musicDescriptionShelfRenderer": { "description": { "runs": [{ "text": "About" }] } } },
        ] } } })
        .to_string();
        let shelves = parse_related(&json);
        assert_eq!(shelves.len(), 1);
        assert_eq!(shelves[0].title, "You might also like");
        assert_eq!(shelves[0].songs[0].id, "abc");
        assert_eq!(shelves[0].songs[0].artist, "Vaundy");
        // "No extra content available" page.
        assert!(parse_related(r#"{"contents":{"messageRenderer":{}}}"#).is_empty());
    }

    /// Live: needs network. `cargo test -p yutu-core raw_watch_next -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn watch_tabs_comments_and_related_live() {
        let tabs = raw_watch_tabs("dQw4w9WgXcQ", "en").await.expect("next");
        let token = tabs.comments.expect("comments token");
        let page = raw_comments(&token, "en").await.expect("comments");
        assert!(page.count.is_some());
        let mut page = page;
        if page.comments.is_empty() {
            let more = page.more.clone().expect("first comments page token");
            page = raw_comments(&more, "en").await.expect("comments page");
        }
        assert!(!page.comments.is_empty());
        let related = raw_related(&tabs.related.expect("related id"), "en")
            .await
            .expect("related");
        assert!(!related.is_empty());
    }
}
