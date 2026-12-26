//! Lyrics translation through Google Translate's free web endpoint.
//!
//! Rules:
//! - One request per batch of lines: the lines go joined by newlines
//!   (POST form body, so long lyrics never hit a URL cap) and come back
//!   in the same order, one translated line per sent line. A batch whose
//!   line count comes back different is split in halves until the
//!   parts line up (a few requests, never one per line), so a merged or
//!   split sentence never shifts every line after it.
//! - No key, no account, no cookies: the same anonymous `gtx` client
//!   Google's own web widgets use. Only the lyric text and the target
//!   language are sent.
//! - Lines already in the target language get no translation (`None`):
//!   the whole batch when the detected source language is the target,
//!   and any line that comes back unchanged (mixed-language songs).
//! - Pure parts (language list, parsing, batching) build without the
//!   `lyrics` feature; the request itself needs it.

/// Target languages offered for translation: `(Google code, the
/// language's own name)`, in picker order.
pub const TRANSLATE_LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("es", "Español"),
    ("pt", "Português"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("it", "Italiano"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("sv", "Svenska"),
    ("da", "Dansk"),
    ("no", "Norsk"),
    ("fi", "Suomi"),
    ("cs", "Čeština"),
    ("ro", "Română"),
    ("hu", "Magyar"),
    ("el", "Ελληνικά"),
    ("ru", "Русский"),
    ("uk", "Українська"),
    ("tr", "Türkçe"),
    ("ar", "العربية"),
    ("he", "עברית"),
    ("hi", "हिन्दी"),
    ("bn", "বাংলা"),
    ("id", "Bahasa Indonesia"),
    ("ms", "Bahasa Melayu"),
    ("tl", "Filipino"),
    ("vi", "Tiếng Việt"),
    ("th", "ไทย"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁體中文"),
];

/// Why a translation did not come back (the UI words it, the log
/// keeps the detail).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranslateError {
    /// No answer at all (offline, DNS, TLS, timeout).
    Network(String),
    /// Google answered with an error status (429 = too many requests).
    Refused(u16),
    /// An answer this code cannot read.
    Answer(String),
}

impl std::fmt::Display for TranslateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TranslateError::Network(e) => write!(f, "translate request failed: {e}"),
            TranslateError::Refused(code) => write!(f, "translate answered HTTP {code}"),
            TranslateError::Answer(e) => write!(f, "translate answer unreadable: {e}"),
        }
    }
}

/// Most characters sent in one request (the endpoint refuses very long
/// bodies; lyrics rarely need more than one batch).
pub const MAX_BATCH_CHARS: usize = 4000;

/// The offered code matching `code` (case-insensitive), or `None`.
pub fn known_language(code: &str) -> Option<&'static str> {
    let code = code.trim();
    TRANSLATE_LANGUAGES
        .iter()
        .find(|(c, _)| c.eq_ignore_ascii_case(code))
        .map(|(c, _)| *c)
}

/// The language's own name for an offered code (the code itself for an
/// unknown one).
pub fn language_label(code: &str) -> &str {
    TRANSLATE_LANGUAGES
        .iter()
        .find(|(c, _)| c.eq_ignore_ascii_case(code))
        .map_or(code, |(_, label)| *label)
}

/// The translation target for an app UI language code (`pt-BR` reads
/// as Portuguese, `zh-CN` stays Simplified Chinese), English when the
/// UI language is not offered.
pub fn target_for_ui_language(ui_code: &str) -> &'static str {
    known_language(ui_code)
        .or_else(|| known_language(ui_code.split(['-', '_']).next().unwrap_or("")))
        .unwrap_or("en")
}

/// True when the detected source language already is `target`: regions
/// are ignored except for Chinese, where Simplified and Traditional are
/// different scripts.
pub fn same_language(detected: &str, target: &str) -> bool {
    let norm = |c: &str| {
        let c = c.trim().to_ascii_lowercase();
        if c.starts_with("zh") {
            match c.as_str() {
                "zh-tw" | "zh-hk" | "zh-hant" => "zh-tw".to_string(),
                _ => "zh-cn".to_string(),
            }
        } else {
            c.split(['-', '_']).next().unwrap_or("").to_string()
        }
    };
    !detected.trim().is_empty() && norm(detected) == norm(target)
}

/// `lines` cut into batches of at most [`MAX_BATCH_CHARS`] (a longer
/// line gets a batch of its own).
pub fn batches(lines: &[String]) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut size = 0usize;
    for line in lines {
        let len = line.chars().count() + 1;
        match out.last_mut() {
            Some(batch) if size + len <= MAX_BATCH_CHARS => {
                batch.push(line.clone());
                size += len;
            }
            _ => {
                out.push(vec![line.clone()]);
                size = len;
            }
        }
    }
    out
}

/// The translated text and detected source language of one `gtx`
/// answer: `[[["translated", "original", ...], ...], null, "en", ...]`.
/// Segments are joined back as sent (they keep the newlines).
pub fn parse_response(body: &str) -> Result<(String, String), TranslateError> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| TranslateError::Answer(e.to_string()))?;
    let segments = v
        .get(0)
        .and_then(|s| s.as_array())
        .ok_or_else(|| TranslateError::Answer("no text".into()))?;
    let mut text = String::new();
    for seg in segments {
        if let Some(t) = seg.get(0).and_then(|t| t.as_str()) {
            text.push_str(t);
        }
    }
    let detected = v
        .get(2)
        .and_then(|d| d.as_str())
        .unwrap_or_default()
        .to_string();
    Ok((text, detected))
}

/// One translation per sent line, or `None` when the translated text's
/// line count differs from `sent` (the caller splits the batch).
/// Lines that come back unchanged, and every line when the source
/// already is `target`, map to `None`.
pub fn align_lines(
    sent: &[String],
    translated: &str,
    detected: &str,
    target: &str,
) -> Option<Vec<Option<String>>> {
    let got: Vec<&str> = translated.trim_end_matches('\n').split('\n').collect();
    if got.len() != sent.len() {
        return None;
    }
    if same_language(detected, target) {
        return Some(vec![None; sent.len()]);
    }
    Some(
        sent.iter()
            .zip(got)
            .map(|(orig, tr)| keep_translation(orig, tr))
            .collect(),
    )
}

/// `tr` unless it says the same as `orig` (case, spacing and
/// punctuation ignored) or is empty.
pub fn keep_translation(orig: &str, tr: &str) -> Option<String> {
    let tr = tr.trim();
    let key = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    (!tr.is_empty() && key(tr) != key(orig)).then(|| tr.to_string())
}

#[cfg(feature = "lyrics")]
const ENDPOINT: &str = "https://translate.googleapis.com/translate_a/single";

/// One `gtx` request: `(translated text, detected source language)`.
#[cfg(feature = "lyrics")]
async fn request(text: &str, target: &str) -> Result<(String, String), TranslateError> {
    let client = crate::lyrics_providers::lyrics_client().map_err(TranslateError::Network)?;
    // Only offered codes go out (letters and `-`): safe in a URL as is.
    let target = known_language(target)
        .ok_or_else(|| TranslateError::Answer(format!("unknown language {target}")))?;
    let url = format!("{ENDPOINT}?client=gtx&sl=auto&tl={target}&dt=t");
    let resp = client
        .post(url)
        .form(&[("q", text)])
        .send()
        .await
        .map_err(|e| TranslateError::Network(e.to_string()))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(TranslateError::Refused(status.as_u16()));
    }
    let body = resp
        .text()
        .await
        .map_err(|e| TranslateError::Network(e.to_string()))?;
    parse_response(&body)
}

/// Translate `lines` into `target` (an offered code): one result per
/// line, in order (`None` = no translation for that line).
#[cfg(feature = "lyrics")]
pub async fn translate_lines(
    lines: Vec<String>,
    target: String,
) -> Result<Vec<Option<String>>, TranslateError> {
    let mut out: Vec<Option<String>> = vec![None; lines.len()];
    let mut at = 0usize;
    for batch in batches(&lines) {
        // Misaligned answers split in halves until each part lines up:
        // a few requests, never one per line (Google rate limits).
        let mut todo = vec![(at, at + batch.len())];
        at += batch.len();
        while let Some((a, b)) = todo.pop() {
            let part = &lines[a..b];
            let (text, detected) = request(&part.join("\n"), &target).await?;
            if b - a == 1 {
                out[a] = if same_language(&detected, &target) {
                    None
                } else {
                    keep_translation(&part[0], text.trim())
                };
                continue;
            }
            match align_lines(part, &text, &detected, &target) {
                Some(aligned) => {
                    for (slot, tr) in out[a..b].iter_mut().zip(aligned) {
                        *slot = tr;
                    }
                }
                None => {
                    let mid = (a + b) / 2;
                    todo.push((mid, b));
                    todo.push((a, mid));
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn parses_segments_and_detected_language() {
        let body = r#"[[["Hello\n","Ciao\n",null,null,10],["world","mondo",null,null,10]],null,"it",null,null,null,1]"#;
        let (text, lang) = parse_response(body).unwrap();
        assert_eq!(text, "Hello\nworld");
        assert_eq!(lang, "it");
        assert!(parse_response("not json").is_err());
        assert!(parse_response("{}").is_err());
    }

    #[test]
    fn aligns_one_translation_per_line() {
        let sent = s(&["Non mi tradiscon mai", "Oh yeah"]);
        let got = align_lines(&sent, "They never betray me\nOh yeah\n", "it", "en").unwrap();
        assert_eq!(got, vec![Some("They never betray me".into()), None]);
        // A merged line misaligns: the caller splits the batch.
        assert_eq!(align_lines(&sent, "one line", "it", "en"), None);
        // Already in the target language: nothing to show.
        assert_eq!(
            align_lines(&sent, "a\nb", "en-US", "en"),
            Some(vec![None, None])
        );
    }

    #[test]
    fn unchanged_lines_get_no_translation() {
        assert_eq!(keep_translation("Oh, yeah!", "oh yeah"), None);
        assert_eq!(keep_translation("x", "  "), None);
        assert_eq!(keep_translation("Amor", "Love"), Some("Love".into()));
    }

    #[test]
    fn languages_and_ui_defaults() {
        assert_eq!(target_for_ui_language("pt-BR"), "pt");
        assert_eq!(target_for_ui_language("zh-CN"), "zh-CN");
        assert_eq!(target_for_ui_language("ja"), "ja");
        assert_eq!(target_for_ui_language("xx"), "en");
        assert_eq!(known_language("ZH-tw"), Some("zh-TW"));
        assert_eq!(language_label("de"), "Deutsch");
        assert!(same_language("zh-CN", "zh-CN"));
        assert!(!same_language("zh-CN", "zh-TW"));
        assert!(!same_language("", "en"));
        // Every offered code is unique.
        let mut codes: Vec<_> = TRANSLATE_LANGUAGES.iter().map(|(c, _)| *c).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), TRANSLATE_LANGUAGES.len());
    }

    #[test]
    fn batches_stay_under_the_cap() {
        let line = "x".repeat(1500);
        let lines = vec![line.clone(), line.clone(), line.clone(), "y".into()];
        let b = batches(&lines);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].len(), 2);
        assert_eq!(b[1], vec![line, "y".to_string()]);
        assert!(batches(&[]).is_empty());
    }

    /// Live: one real request (network).
    #[cfg(feature = "lyrics")]
    #[tokio::test]
    #[ignore]
    async fn translates_italian_lines_live() {
        let got = translate_lines(s(&["Non mi tradiscon mai", "Sono i compagni"]), "en".into())
            .await
            .unwrap();
        assert_eq!(got.len(), 2);
        assert!(got[0].is_some(), "{got:?}");
    }
}
