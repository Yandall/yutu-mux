//! Lyrics translation: the lyrics' own translation first (Better
//! Lyrics TTML, picked by the UI), then Better Lyrics' Unison translate
//! service, then Google Translate's free web endpoint for what is left.
//!
//! Rules:
//! - Unison (`POST /translate`, JSON lines + target) answers every line
//!   in one request and caches server side, so most songs never reach
//!   Google. Google gets only the lines Unison says need a translation
//!   but left without one, or every line when Unison fails.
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

/// The lyrics' own translation (`LyricLine::translations`, keyed by
/// language tag) for `target`, when the provider ships one.
pub fn provider_translation<'a>(
    translations: &'a std::collections::BTreeMap<String, String>,
    target: &str,
) -> Option<&'a str> {
    translations
        .iter()
        .find(|(lang, text)| same_language(lang, target) && !text.trim().is_empty())
        .map(|(_, text)| text.trim())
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

/// Better Lyrics' translate service (Unison).
#[cfg(feature = "lyrics")]
pub const UNISON_TRANSLATE_URL: &str = "https://unison.betterlyrics.org/translate";

/// One Unison answer read into `(translation per line, needs a
/// translation per line)`. `{"lines":[{"translation":..,
/// "needsTranslation":bool},..],"detectedLang":"ja",..}`: a line that
/// needs none, a translation equal to its line and every line of a song
/// already in `target` read as `None` and not needed. A line count that
/// differs from `sent` is an unreadable answer.
pub fn parse_unison(
    sent: &[String],
    body: &str,
    target: &str,
) -> Result<(Vec<Option<String>>, Vec<bool>), TranslateError> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| TranslateError::Answer(e.to_string()))?;
    let lines = v
        .get("lines")
        .and_then(|l| l.as_array())
        .ok_or_else(|| TranslateError::Answer("no lines".into()))?;
    if lines.len() != sent.len() {
        return Err(TranslateError::Answer(format!(
            "{} lines for {} sent",
            lines.len(),
            sent.len()
        )));
    }
    let detected = v
        .get("detectedLang")
        .and_then(|d| d.as_str())
        .unwrap_or_default();
    if same_language(detected, target) {
        return Ok((vec![None; sent.len()], vec![false; sent.len()]));
    }
    let mut out = Vec::with_capacity(sent.len());
    let mut needs = Vec::with_capacity(sent.len());
    for (orig, line) in sent.iter().zip(lines) {
        let need = line
            .get("needsTranslation")
            .and_then(|n| n.as_bool())
            .unwrap_or(true)
            && !orig.trim().is_empty();
        let tr = if need {
            line.get("translation")
                .and_then(|t| t.as_str())
                .and_then(|t| keep_translation(orig, t))
        } else {
            None
        };
        out.push(tr);
        needs.push(need);
    }
    Ok((out, needs))
}

/// One Unison request for `lines` (a batch).
#[cfg(feature = "lyrics")]
async fn unison_request(
    lines: &[String],
    target: &str,
) -> Result<(Vec<Option<String>>, Vec<bool>), TranslateError> {
    let client = crate::lyrics_providers::lyrics_client().map_err(TranslateError::Network)?;
    let resp = client
        .post(UNISON_TRANSLATE_URL)
        .json(&serde_json::json!({ "lines": lines, "to": target }))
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
    parse_unison(lines, &body, target)
}

/// Unison translations for every line, batched like Google's.
#[cfg(feature = "lyrics")]
async fn unison_translate(
    lines: &[String],
    target: &str,
) -> Result<(Vec<Option<String>>, Vec<bool>), TranslateError> {
    let mut out = Vec::with_capacity(lines.len());
    let mut needs = Vec::with_capacity(lines.len());
    for batch in batches(lines) {
        let (tr, need) = unison_request(&batch, target).await?;
        out.extend(tr);
        needs.extend(need);
    }
    Ok((out, needs))
}

/// What [`translate_lines`] hands back: one result per sent line, in
/// order (`None` = no translation for that line). `complete` is false
/// when Google failed on Unison's leftovers: those `None`s mean "not
/// known", so callers must not keep them as "needs none".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Translated {
    pub lines: Vec<Option<String>>,
    pub complete: bool,
}

/// Translate `lines` into `target` (an offered code). Unison first;
/// Google for the lines it left (a Google failure there keeps Unison's
/// answer, incomplete) or for every line when Unison fails.
#[cfg(feature = "lyrics")]
pub async fn translate_lines(
    lines: Vec<String>,
    target: String,
) -> Result<Translated, TranslateError> {
    known_language(&target)
        .ok_or_else(|| TranslateError::Answer(format!("unknown language {target}")))?;
    match unison_translate(&lines, &target).await {
        Ok((mut out, needs)) => {
            let left: Vec<usize> = (0..lines.len())
                .filter(|&i| needs[i] && out[i].is_none())
                .collect();
            if left.is_empty() {
                return Ok(Translated {
                    lines: out,
                    complete: true,
                });
            }
            let rest: Vec<String> = left.iter().map(|&i| lines[i].clone()).collect();
            let complete = match google_translate_lines(rest, &target).await {
                Ok(tr) => {
                    for (i, t) in left.into_iter().zip(tr) {
                        out[i] = t;
                    }
                    true
                }
                Err(e) => {
                    crate::app_log::warn("translate", format!("google leftovers: {e}"));
                    false
                }
            };
            Ok(Translated {
                lines: out,
                complete,
            })
        }
        Err(e) => {
            crate::app_log::warn("translate", format!("unison: {e}"));
            Ok(Translated {
                lines: google_translate_lines(lines, &target).await?,
                complete: true,
            })
        }
    }
}

/// Google `gtx` translations for `lines`, one result per line.
#[cfg(feature = "lyrics")]
async fn google_translate_lines(
    lines: Vec<String>,
    target: &str,
) -> Result<Vec<Option<String>>, TranslateError> {
    let target = target.to_string();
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

    #[test]
    fn unison_answers_read_per_line() {
        let sent = s(&["Ciao amore", "OK", "", "Hello"]);
        let body = r#"{"lines":[
            {"translation":"Hello love","romanization":null,"needsTranslation":true},
            {"translation":"OK","romanization":null,"needsTranslation":true},
            {"translation":"","romanization":null,"needsTranslation":true},
            {"translation":null,"romanization":null,"needsTranslation":false}
        ],"detectedLang":"it","provider":"google-lyrics-translate","cached":true}"#;
        let (tr, needs) = parse_unison(&sent, body, "en").unwrap();
        assert_eq!(tr, vec![Some("Hello love".into()), None, None, None]);
        // "OK" was needed but came back unchanged: Google may try it;
        // the blank line and the English one are never needed.
        assert_eq!(needs, vec![true, true, false, false]);
    }

    #[test]
    fn unison_answer_in_the_target_or_misaligned() {
        let sent = s(&["Hello", "World"]);
        let same = r#"{"lines":[{"translation":"Hola","needsTranslation":true},
            {"translation":"Mundo","needsTranslation":true}],"detectedLang":"es"}"#;
        assert_eq!(
            parse_unison(&sent, same, "es").unwrap(),
            (vec![None, None], vec![false, false])
        );
        let short = r#"{"lines":[{"translation":"Hola","needsTranslation":true}]}"#;
        assert!(matches!(
            parse_unison(&sent, short, "es"),
            Err(TranslateError::Answer(_))
        ));
        assert!(matches!(
            parse_unison(&sent, "<html>", "es"),
            Err(TranslateError::Answer(_))
        ));
    }

    #[test]
    fn provider_translation_matches_the_target_language() {
        let mut map = std::collections::BTreeMap::new();
        map.insert("en-US".to_string(), " Hello ".to_string());
        map.insert("zh-Hant".to_string(), "你好".to_string());
        assert_eq!(provider_translation(&map, "en"), Some("Hello"));
        assert_eq!(provider_translation(&map, "zh-TW"), Some("你好"));
        assert_eq!(provider_translation(&map, "zh-CN"), None);
        assert_eq!(provider_translation(&map, "es"), None);
    }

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
        assert!(got.complete);
        let got = got.lines;
        assert_eq!(got.len(), 2);
        assert!(got[0].is_some(), "{got:?}");
    }

    #[cfg(feature = "lyrics")]
    #[tokio::test]
    #[ignore = "network"]
    async fn unison_and_google_each_translate_live() {
        let lines = s(&["Non mi tradiscon mai", "Sono i compagni"]);
        let (tr, _) = unison_translate(&lines, "en").await.unwrap();
        assert!(tr[0].is_some(), "unison {tr:?}");
        let tr = google_translate_lines(lines, "en").await.unwrap();
        assert!(tr[0].is_some(), "google {tr:?}");
    }
}
