//! The signed-in account's name and picture (`account/account_menu`).
//!
//! The web client reads its top-right avatar menu from this endpoint:
//! the active account header carries the display name, the channel
//! handle and the profile photo. Signed-in only: an anonymous session
//! has no account to describe, so it never sends the request.

use serde_json::Value;

use crate::raw_browse::post_json_as;
use crate::raw_search::SearchAuth;

const ACCOUNT_MENU_URL: &str =
    "https://music.youtube.com/youtubei/v1/account/account_menu?alt=json&prettyPrint=false&key=AIzaSyC9XL3ZjWddXya6X74dJoCTL-WEYFDNX30";

const ACCOUNT_TIMEOUT_SECS: u64 = 10;

/// Who is signed in, as the avatar menu shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountInfo {
    /// Display name ("Jane Doe").
    pub name: String,
    /// Channel handle ("@jane"), when the account has one.
    pub handle: Option<String>,
    /// Largest profile photo offered (square), when there is one.
    pub photo_url: Option<String>,
}

/// Read the signed-in account's name and photo.
pub async fn fetch_account_info(auth: &SearchAuth) -> Result<AccountInfo, String> {
    if !auth.authed() {
        return Err("account info needs a signed-in session".into());
    }
    let body = serde_json::json!({ "context": crate::innertube::web_context() });
    let text = post_json_as(ACCOUNT_MENU_URL, &body, auth, ACCOUNT_TIMEOUT_SECS)
        .await
        .map_err(|e| e.message())?;
    parse_account_info(&text)
}

/// The active account header of an `account_menu` answer. Errors on
/// unparseable JSON or a header without a name.
pub fn parse_account_info(text: &str) -> Result<AccountInfo, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| format!("account json: {e}"))?;
    let header = root
        .pointer(
            "/actions/0/openPopupAction/popup/multiPageMenuRenderer/header/activeAccountHeaderRenderer",
        )
        .ok_or("account menu without an account header")?;
    let name = runs_text(header.get("accountName")).ok_or("account header without a name")?;
    let handle = runs_text(header.get("channelHandle"));
    let photo_url = header
        .pointer("/accountPhoto/thumbnails")
        .and_then(Value::as_array)
        .and_then(|thumbs| {
            thumbs
                .iter()
                .filter_map(|t| {
                    let url = t.get("url").and_then(Value::as_str)?;
                    let w = t.get("width").and_then(Value::as_u64).unwrap_or(0);
                    (!url.is_empty()).then_some((w, url))
                })
                .max_by_key(|(w, _)| *w)
                .map(|(_, url)| absolute_url(url))
        });
    Ok(AccountInfo {
        name,
        handle,
        photo_url,
    })
}

/// Joined text of a `{ "runs": [...] }` (or `{ "simpleText" }`) node.
fn runs_text(node: Option<&Value>) -> Option<String> {
    let node = node?;
    let text = if let Some(s) = node.get("simpleText").and_then(Value::as_str) {
        s.to_string()
    } else {
        node.get("runs")?
            .as_array()?
            .iter()
            .filter_map(|r| r.get("text").and_then(Value::as_str))
            .collect::<String>()
    };
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// Photo URLs can come protocol-relative (`//yt3.ggpht.com/...`).
fn absolute_url(url: &str) -> String {
    if url.starts_with("//") {
        format!("https:{url}")
    } else {
        url.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(header: Value) -> String {
        serde_json::json!({"actions": [{"openPopupAction": {"popup": {
            "multiPageMenuRenderer": {"header": {"activeAccountHeaderRenderer": header}}
        }}}]})
        .to_string()
    }

    #[test]
    fn reads_name_handle_and_largest_photo() {
        let text = answer(serde_json::json!({
            "accountName": {"runs": [{"text": "Jane Doe"}]},
            "channelHandle": {"runs": [{"text": "@jane"}]},
            "accountPhoto": {"thumbnails": [
                {"url": "https://yt3.ggpht.com/a=s48", "width": 48, "height": 48},
                {"url": "//yt3.ggpht.com/a=s88", "width": 88, "height": 88},
            ]},
        }));
        let info = parse_account_info(&text).unwrap();
        assert_eq!(
            info,
            AccountInfo {
                name: "Jane Doe".into(),
                handle: Some("@jane".into()),
                photo_url: Some("https://yt3.ggpht.com/a=s88".into()),
            }
        );
    }

    #[test]
    fn handle_and_photo_are_optional() {
        let text = answer(serde_json::json!({
            "accountName": {"simpleText": "Jane"},
        }));
        let info = parse_account_info(&text).unwrap();
        assert_eq!(info.name, "Jane");
        assert_eq!(info.handle, None);
        assert_eq!(info.photo_url, None);
    }

    #[test]
    fn missing_header_or_name_is_an_error() {
        assert!(parse_account_info("{}").is_err());
        assert!(parse_account_info(&answer(serde_json::json!({}))).is_err());
        assert!(parse_account_info("not json").is_err());
    }
}
