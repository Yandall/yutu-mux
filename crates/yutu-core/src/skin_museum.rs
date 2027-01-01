//! The Winamp Skin Museum (skins.webamp.org): browse and search classic
//! skins for the theme picker, and download one.
//!
//! Rules:
//! - A skin is known by its MD5 only; picture and file addresses are
//!   built from it here, never taken from an answer.
//! - Skins the museum marks as not safe for work are left out.
//! - Requests happen when the user opens that list, searches or asks
//!   for more, never on their own.

/// One skin of the museum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MuseumSkin {
    /// 32 lowercase hex digits.
    pub md5: String,
    /// Display name, from its file name.
    pub name: String,
}

/// One page of the list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MuseumPage {
    pub skins: Vec<MuseumSkin>,
    /// Entries the server sent, left-out ones included (what the next
    /// page's offset counts).
    pub taken: usize,
    /// Nothing comes after this page.
    pub end: bool,
}

/// Whether `s` is a skin's MD5.
#[must_use]
pub fn valid_md5(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Read one answer (`skins` or `search_classic_skins`).
#[cfg_attr(not(feature = "http"), allow(dead_code))]
fn parse_page(v: &serde_json::Value, asked: usize) -> Option<MuseumPage> {
    let data = v.get("data")?;
    let list = data
        .get("search_classic_skins")
        .or_else(|| data.get("skins")?.get("nodes"))?
        .as_array()?;
    let skins = list
        .iter()
        .filter(|s| s.get("nsfw").and_then(|n| n.as_bool()) != Some(true))
        .filter_map(|s| {
            let md5 = s.get("md5")?.as_str()?;
            let file = s.get("filename").and_then(|f| f.as_str()).unwrap_or("Skin");
            let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
            let clean: String = stem.chars().filter(|c| !c.is_control()).take(80).collect();
            valid_md5(md5).then(|| MuseumSkin {
                md5: md5.to_string(),
                name: crate::winamp::skin_name(&clean),
            })
        })
        .collect();
    Some(MuseumPage {
        skins,
        taken: list.len(),
        end: list.len() < asked,
    })
}

#[cfg(feature = "http")]
mod http {
    use super::*;
    use crate::better_lyrics_theme::http::{client, get};

    const API: &str = "https://skins.webamp.org/graphql";
    const FILES: &str = "https://r2.webampskins.org";
    const MAX_ANSWER_BYTES: usize = 1024 * 1024;
    const MAX_SCREENSHOT_BYTES: usize = 2 * 1024 * 1024;

    /// `first` skins from `offset`, the museum's own order, or the best
    /// matches for `query`.
    pub async fn fetch_skins(
        query: String,
        first: usize,
        offset: usize,
    ) -> Result<MuseumPage, String> {
        crate::net::check()?;
        let fields = "md5 filename nsfw";
        let ask = if query.trim().is_empty() {
            format!(
                "query($first: Int!, $offset: Int!) {{ skins(first: $first, offset: $offset, sort: MUSEUM) {{ nodes {{ {fields} }} }} }}"
            )
        } else {
            format!(
                "query($query: String!, $first: Int!, $offset: Int!) {{ search_classic_skins(query: $query, first: $first, offset: $offset) {{ {fields} }} }}"
            )
        };
        let mut vars = serde_json::json!({ "first": first, "offset": offset });
        if !query.trim().is_empty() {
            vars["query"] = query.trim().into();
        }
        let mut res = client()?
            .post(API)
            .json(&serde_json::json!({ "query": ask, "variables": vars }))
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        if !res.status().is_success() {
            return Err(format!("the server answered {}", res.status()));
        }
        let mut body = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|e| e.without_url().to_string())? {
            if body.len() + chunk.len() > MAX_ANSWER_BYTES {
                return Err("the answer is too large".into());
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body)
            .ok()
            .and_then(|v| parse_page(&v, first))
            .ok_or_else(|| "the skin list could not be read".into())
    }

    async fn file(path: &str, md5: &str, ext: &str, cap: usize) -> Result<Vec<u8>, String> {
        if !valid_md5(md5) {
            return Err("unknown skin".into());
        }
        get(&client()?, &format!("{FILES}/{path}/{md5}.{ext}"), cap)
            .await?
            .ok_or_else(|| "the file is missing".into())
    }

    /// A picture of the skin (PNG).
    pub async fn fetch_screenshot(md5: &str) -> Result<Vec<u8>, String> {
        file("screenshots", md5, "png", MAX_SCREENSHOT_BYTES).await
    }

    /// The skin itself (`.wsz`).
    pub async fn fetch_skin(md5: &str) -> Result<Vec<u8>, String> {
        file("skins", md5, "wsz", crate::winamp::MAX_WSZ_BYTES as usize).await
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[tokio::test]
        #[ignore = "network"]
        async fn live_museum_lists_searches_and_downloads() {
            let page = fetch_skins(String::new(), 6, 0).await.unwrap();
            assert!(!page.skins.is_empty() && !page.end);
            let found = fetch_skins("zelda".into(), 6, 0).await.unwrap();
            assert!(!found.skins.is_empty());
            let skin = &found.skins[0];
            assert!(fetch_screenshot(&skin.md5).await.unwrap().len() > 1000);
            let wsz = fetch_skin(&page.skins[0].md5).await.unwrap();
            crate::winamp::Wsz::read(&wsz).unwrap();
        }
    }
}

#[cfg(feature = "http")]
pub use http::{fetch_screenshot, fetch_skin, fetch_skins};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_keep_safe_known_skins() {
        let md5 = "5e4f10275dcb1fb211d4a8b4f1bda236";
        let v = serde_json::json!({"data": {"skins": {"nodes": [
            {"md5": md5, "filename": "base-2.91.wsz", "nsfw": false},
            {"md5": md5, "filename": "x.wsz", "nsfw": true},
            {"md5": "../../etc", "filename": "y.wsz", "nsfw": false},
        ]}}});
        let page = parse_page(&v, 3).unwrap();
        assert_eq!(page.skins.len(), 1);
        assert_eq!(page.skins[0].md5, md5);
        assert!(!page.skins[0].name.is_empty());
        assert_eq!((page.taken, page.end), (3, false));
        let v = serde_json::json!({"data": {"search_classic_skins": []}});
        let page = parse_page(&v, 3).unwrap();
        assert!(page.skins.is_empty() && page.end);
        assert!(parse_page(&serde_json::json!({"errors": []}), 3).is_none());
    }
}
