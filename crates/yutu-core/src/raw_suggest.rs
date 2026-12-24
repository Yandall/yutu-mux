//! Raw Innertube search suggestions with the account's search history.
//!
//! The typed `ytmapi-rs` parse keeps the history flag but drops the
//! row's removal token, so this module POSTs
//! `music/get_search_suggestions` itself, as the signed-in session
//! when there is one (history lives on the account, exactly like the
//! web client). An empty input answers with recent searches only, the
//! list the web shows on focusing an empty search box. History rows
//! carry the `feedback` token that removes them from the account
//! ([`remove_search_history`]), so a removal syncs everywhere.

use serde_json::Value;

pub use crate::models::Suggestion;
use crate::raw_browse::post_json_as;
use crate::raw_search::SearchAuth;

const SUGGEST_URL: &str =
    "https://music.youtube.com/youtubei/v1/music/get_search_suggestions?alt=json&prettyPrint=false&key=AIzaSyC9XL3ZjWddXya6X74dJoCTL-WEYFDNX30";

const FEEDBACK_URL: &str =
    "https://music.youtube.com/youtubei/v1/feedback?alt=json&prettyPrint=false&key=AIzaSyC9XL3ZjWddXya6X74dJoCTL-WEYFDNX30";

const SUGGEST_TIMEOUT_SECS: u64 = 10;

/// Text suggestions for `input` in server order (history rows first,
/// like the web). Empty `input` asks for recent searches only, which
/// needs a signed-in session: anonymous gets an empty list without a
/// request. A rejected session retries anonymously for typed input
/// (suggestions still help) and gives up for empty input.
pub async fn raw_search_suggestions(
    input: &str,
    auth: &SearchAuth,
) -> Result<Vec<Suggestion>, String> {
    if input.len() > crate::security::MAX_SEARCH_QUERY_LEN {
        return Err("search query too long".into());
    }
    let history_only = input.trim().is_empty();
    if history_only && !auth.authed() {
        return Ok(Vec::new());
    }
    let body = serde_json::json!({
        "context": crate::innertube::web_context(),
        "input": input,
    });
    let text = match post_json_as(SUGGEST_URL, &body, auth, SUGGEST_TIMEOUT_SECS).await {
        Ok(text) => text,
        Err(crate::raw_browse::BrowseFail::Auth) if auth.authed() && !history_only => {
            crate::app_log::warn(
                "yutu-search",
                "authed suggestions rejected: retrying anonymous",
            );
            post_json_as(
                SUGGEST_URL,
                &body,
                &SearchAuth::anonymous(),
                SUGGEST_TIMEOUT_SECS,
            )
            .await
            .map_err(|e| e.message())?
        }
        Err(e) => return Err(e.message()),
    };
    let mut rows = parse_suggestions(&text)?;
    if history_only {
        rows.retain(Suggestion::is_history);
    }
    Ok(rows)
}

/// Remove one search from the account's history (the row's
/// `history_token`). Never retried anonymously: only the account
/// holds the history.
pub async fn remove_search_history(token: &str, auth: &SearchAuth) -> Result<(), String> {
    if !auth.authed() {
        return Err("removing search history needs a signed-in session".into());
    }
    let body = serde_json::json!({
        "context": crate::innertube::web_context(),
        "feedbackTokens": [token],
        "isFeedbackTokenUnencrypted": false,
        "shouldMerge": false,
    });
    let text = post_json_as(FEEDBACK_URL, &body, auth, SUGGEST_TIMEOUT_SECS)
        .await
        .map_err(|e| e.message())?;
    let root: Value = serde_json::from_str(&text).map_err(|e| format!("feedback json: {e}"))?;
    if crate::raw_artist::feedback_processed(&root) {
        Ok(())
    } else {
        Err("history removal was not processed".into())
    }
}

/// Text rows of a `get_search_suggestions` answer, in server order:
/// `historySuggestionRenderer` (with its removal token) and
/// `searchSuggestionRenderer` rows from every section. Rich rows
/// (songs, artists) and unknown renderers are skipped; repeated texts
/// keep the first. Only unparseable JSON errors.
pub fn parse_suggestions(text: &str) -> Result<Vec<Suggestion>, String> {
    let root: Value =
        serde_json::from_str(text).map_err(|e| format!("search suggestions json: {e}"))?;
    let mut out: Vec<Suggestion> = Vec::new();
    let sections = root
        .get("contents")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    for section in sections {
        let items = section
            .pointer("/searchSuggestionsSectionRenderer/contents")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        for item in items {
            let (renderer, history) = if let Some(r) = item.get("historySuggestionRenderer") {
                (r, true)
            } else if let Some(r) = item.get("searchSuggestionRenderer") {
                (r, false)
            } else {
                continue;
            };
            let Some(text) = suggestion_text(renderer) else {
                continue;
            };
            let history_token = if history {
                renderer
                    .pointer("/serviceEndpoint/feedbackEndpoint/feedbackToken")
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty())
                    .map(str::to_string)
            } else {
                None
            };
            if out.iter().any(|s| s.text == text) {
                continue;
            }
            out.push(Suggestion {
                text,
                history_token,
            });
        }
    }
    Ok(out)
}

/// What the row searches: its endpoint query, else the joined runs.
fn suggestion_text(renderer: &Value) -> Option<String> {
    let query = renderer
        .pointer("/navigationEndpoint/searchEndpoint/query")
        .and_then(Value::as_str)
        .map(str::to_string);
    let text = query.or_else(|| {
        let runs = renderer.pointer("/suggestion/runs")?.as_array()?;
        Some(
            runs.iter()
                .filter_map(|r| r.get("text").and_then(Value::as_str))
                .collect::<String>(),
        )
    })?;
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history(text: &str, token: &str) -> Value {
        serde_json::json!({"historySuggestionRenderer": {
            "suggestion": {"runs": [{"text": text}]},
            "navigationEndpoint": {"searchEndpoint": {"query": text}},
            "serviceEndpoint": {"feedbackEndpoint": {"feedbackToken": token}},
        }})
    }

    fn prediction(bold: &str, rest: &str) -> Value {
        serde_json::json!({"searchSuggestionRenderer": {
            "suggestion": {"runs": [{"text": bold, "bold": true}, {"text": rest}]},
        }})
    }

    #[test]
    fn history_rows_keep_their_token_and_order() {
        let body = serde_json::json!({"contents": [
            {"searchSuggestionsSectionRenderer": {"contents": [
                history("siames", "tok-1"),
                prediction("siames", "e dream"),
                prediction("siames", " the wolf"),
            ]}},
            {"searchSuggestionsSectionRenderer": {"contents": [
                {"musicResponsiveListItemRenderer": {}},
            ]}},
        ]});
        let rows = parse_suggestions(&body.to_string()).unwrap();
        assert_eq!(
            rows,
            vec![
                Suggestion {
                    text: "siames".into(),
                    history_token: Some("tok-1".into()),
                },
                Suggestion::from("siamese dream"),
                Suggestion::from("siames the wolf"),
            ]
        );
        assert!(rows[0].is_history());
        assert!(!rows[1].is_history());
    }

    #[test]
    fn duplicate_texts_keep_the_history_row() {
        let body = serde_json::json!({"contents": [
            {"searchSuggestionsSectionRenderer": {"contents": [
                history("queen", "tok-q"),
                prediction("queen", ""),
            ]}},
        ]});
        let rows = parse_suggestions(&body.to_string()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].history_token.as_deref(), Some("tok-q"));
    }

    #[test]
    fn empty_and_unknown_answers_parse_to_nothing() {
        assert!(parse_suggestions("{}").unwrap().is_empty());
        let body = serde_json::json!({"contents": [
            {"searchSuggestionsSectionRenderer": {"contents": [
                {"somethingNew": {}},
                {"searchSuggestionRenderer": {"suggestion": {"runs": [{"text": "  "}]}}},
            ]}},
        ]});
        assert!(parse_suggestions(&body.to_string()).unwrap().is_empty());
        assert!(parse_suggestions("not json").is_err());
    }

    #[test]
    fn anonymous_history_asks_nothing() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let rows = rt
            .block_on(raw_search_suggestions("  ", &SearchAuth::anonymous()))
            .unwrap();
        assert!(rows.is_empty());
        let err = rt
            .block_on(remove_search_history("tok", &SearchAuth::anonymous()))
            .unwrap_err();
        assert!(err.contains("signed-in"));
    }
}
