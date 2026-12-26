//! Better Lyrics provider: lyrics from Unison, the community lyrics
//! service of the Better Lyrics project (`https://unison.betterlyrics.org`).
//!
//! `GET /lyrics?v=<videoId>&song=..&artist=..&duration=..[&album=..]`
//! needs no keys and answers `{"success":true,"data":{..}}` with the
//! lyrics in `data.lyrics` and their shape in `data.format`: `ttml`
//! (Apple-style, word or line timing), `lrc` (line timing, `richsync`
//! adds inline `<mm:ss.xx>` word tags) or `plain`. A miss is a 404.
//!
//! The main Better Lyrics API is not used: it requires a Cloudflare
//! Turnstile token, which only a browser can produce. Its translate
//! endpoint is not used either (a Google Translate relay).
//!
//! Rules:
//! - Every TTML `<p>` becomes one [`LyricLine`] at its `begin`; each
//!   `<div>` (a verse, chorus, ...) is a stanza, separated by the same
//!   empty-text markers `parse_lrc` emits for blank LRC lines.
//! - Timed `<span>`s become the line's [`LyricWord`]s (karaoke); the
//!   words joined always spell the line text exactly.
//! - Background vocals (`ttm:role="x-bg"`) stay on their line in
//!   parentheses; inline translation spans are dropped.
//! - Romanization comes from the head's `<transliterations>` (matched
//!   by `itunes:key`) or inline `x-roman` spans, into
//!   [`LyricLine::romanized`].
//! - Richsync LRC keeps its `<mm:ss.xx>` word tags as words.

use std::collections::HashMap;

use crate::lyrics_providers::{parse_lrc, parse_timestamp, LyricLine, LyricWord, LyricsResult};

/// Unison lyrics endpoint.
pub const UNISON_LYRICS_URL: &str = "https://unison.betterlyrics.org/lyrics";

/// Largest TTML document parsed (a long song with word timing is ~100 KB).
const MAX_TTML_BYTES: usize = 2 * 1024 * 1024;

/// Build the Unison lookup URL. `album` is omitted when `None` or empty.
#[cfg(feature = "lyrics")]
pub(crate) fn unison_url(
    video_id: &str,
    artist: &str,
    title: &str,
    album: Option<&str>,
    duration_secs: u32,
) -> String {
    use crate::lyrics_providers::percent_encode;
    let mut url = format!(
        "{UNISON_LYRICS_URL}?v={}&song={}&artist={}&duration={duration_secs}",
        percent_encode(video_id),
        percent_encode(title),
        percent_encode(artist),
    );
    if let Some(album) = album.filter(|a| !a.is_empty()) {
        url.push_str(&format!("&album={}", percent_encode(album)));
    }
    url
}

/// Turn one Unison record (`data.format` + `data.lyrics`) into a
/// [`LyricsResult`]. Unknown formats and empty lyrics read as no lyrics.
pub fn unison_to_result(format: &str, lyrics: &str) -> Result<LyricsResult, String> {
    let synced = match format.trim().to_ascii_lowercase().as_str() {
        "ttml" => match parse_ttml(lyrics)? {
            TtmlLyrics::Synced(lines) => lines,
            TtmlLyrics::Plain(text) => return plain_result(&text),
        },
        "lrc" => parse_richsync_lrc(lyrics),
        "plain" => return plain_result(lyrics),
        _ => return Err("better lyrics: unsupported lyrics format".to_string()),
    };
    if synced.iter().all(|l| l.text.trim().is_empty()) {
        return Err("better lyrics: no lyrics found".to_string());
    }
    let plain = synced
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    Ok(LyricsResult {
        plain,
        synced,
        instrumental: false,
    })
}

fn plain_result(text: &str) -> Result<LyricsResult, String> {
    let plain = text.trim();
    if plain.is_empty() {
        return Err("better lyrics: no lyrics found".to_string());
    }
    Ok(LyricsResult {
        plain: plain.to_string(),
        synced: Vec::new(),
        instrumental: false,
    })
}

/// Drop inline word timing (`<mm:ss.xx>`, enhanced LRC) so only the line
/// tags remain for [`parse_lrc`]. Angle brackets that are not a timestamp
/// stay as text.
pub(crate) fn strip_word_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('>') {
            Some(close) if parse_timestamp(&after[..close]).is_some() => {
                rest = &after[close + 1..];
            }
            _ => {
                out.push('<');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// LRC lines via [`parse_lrc`], plus word timing from inline `<mm:ss.xx>`
/// tags (enhanced LRC): each tag times the text up to the next tag; the
/// last word of a line ends at its closing tag, or else at the next
/// line's start.
pub(crate) fn parse_richsync_lrc(input: &str) -> Vec<LyricLine> {
    let mut lines = parse_lrc(&strip_word_tags(input));
    // (line start, words as pieces) per raw line that has word tags.
    let mut raw: Vec<(u64, Vec<Piece>)> = Vec::new();
    for raw_line in input.lines() {
        let mut rest = raw_line.trim_start();
        let mut starts = Vec::new();
        while let Some(tag) = rest.strip_prefix('[') {
            let Some(close) = tag.find(']') else { break };
            match parse_timestamp(&tag[..close]) {
                Some(ms) => starts.push(ms),
                None => break,
            }
            rest = &tag[close + 1..];
        }
        if starts.is_empty() || !rest.contains('<') {
            continue;
        }
        let mut pieces: Vec<Piece> = Vec::new();
        let mut current: Option<u64> = None;
        let mut text = String::new();
        let mut tail = rest;
        loop {
            let next_tag = tail.find('<').and_then(|open| {
                let after = &tail[open + 1..];
                let close = after.find('>')?;
                parse_timestamp(&after[..close]).map(|ms| (open, open + 1 + close + 1, ms))
            });
            let (seg, after, ms) = match next_tag {
                Some((open, end, ms)) => (&tail[..open], Some(&tail[end..]), Some(ms)),
                None => (tail, None, None),
            };
            text.push_str(seg);
            if let Some(ms) = ms {
                if !text.is_empty() {
                    pieces.push(Piece {
                        text: std::mem::take(&mut text),
                        time: current.map(|s| (s, ms.max(s))),
                    });
                }
                current = Some(ms);
            }
            match after {
                Some(a) => tail = a,
                None => break,
            }
        }
        if !text.is_empty() {
            // Open end: closed below at the next line's start.
            pieces.push(Piece {
                text,
                time: current.map(|s| (s, u64::MAX)),
            });
        }
        for start in starts {
            raw.push((start, pieces.clone()));
        }
    }
    // Every line's start, timed words or not: an open last word runs
    // to whichever line comes next.
    let mut starts: Vec<u64> = lines.iter().map(|l| l.start_ms).collect();
    starts.dedup();
    let mut words_by_line: HashMap<(u64, String), Vec<LyricWord>> = HashMap::new();
    for (start, pieces) in &raw {
        let next_start = starts.iter().copied().find(|s| s > start);
        let pieces: Vec<Piece> = pieces
            .iter()
            .map(|p| Piece {
                text: p.text.clone(),
                time: p.time.map(|(s, e)| {
                    let end = if e == u64::MAX {
                        next_start.unwrap_or(s + 1000).max(s)
                    } else {
                        e
                    };
                    (s, end)
                }),
            })
            .collect();
        let (text, words) = assemble(&pieces);
        words_by_line.insert((*start, text), words);
    }
    for line in &mut lines {
        if let Some(words) = words_by_line.remove(&(line.start_ms, line.text.clone())) {
            line.words = words;
        }
    }
    lines
}

/// What a TTML document holds once flattened to lines.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TtmlLyrics {
    /// Timed lines, stanza markers included.
    Synced(Vec<LyricLine>),
    /// No line carried a usable `begin` (`itunes:timing="None"`).
    Plain(String),
}

/// Parse a TTML clock value into milliseconds: `h:mm:ss.fff`, `m:ss.fff`,
/// `ss.fff` or an offset with a unit (`12.5s`, `250ms`, `1.5m`, `0.1h`).
/// `None` for anything else. Never panics.
pub(crate) fn parse_ttml_time(value: &str) -> Option<u64> {
    let v = value.trim();
    if v.is_empty() {
        return None;
    }
    let secs_of = |s: &str| -> Option<f64> {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            return None;
        }
        s.parse::<f64>().ok().filter(|f| f.is_finite())
    };
    let (num, scale) = if let Some(n) = v.strip_suffix("ms") {
        (n, 0.001)
    } else if let Some(n) = v.strip_suffix('s') {
        (n, 1.0)
    } else if let Some(n) = v.strip_suffix('m') {
        (n, 60.0)
    } else if let Some(n) = v.strip_suffix('h') {
        (n, 3600.0)
    } else {
        let parts: Vec<&str> = v.split(':').collect();
        if parts.len() > 3 {
            return None;
        }
        let mut total = 0.0;
        for (i, part) in parts.iter().enumerate() {
            let last = i + 1 == parts.len();
            if !last && part.contains('.') {
                return None;
            }
            let n = secs_of(part)?;
            if i > 0 && n >= 60.0 {
                return None;
            }
            total = total * 60.0 + n;
        }
        return Some((total * 1000.0).round() as u64);
    };
    Some((secs_of(num)? * scale * 1000.0).round() as u64)
}

/// A run of line text, timed when it came from a timed `<span>` (or a
/// word tag), untimed for the spaces and punctuation between them.
#[derive(Debug, Clone)]
struct Piece {
    text: String,
    time: Option<(u64, u64)>,
}

/// One `<p>` read: its text runs and its inline romanization.
#[derive(Default)]
struct LineParts {
    pieces: Vec<Piece>,
    roman: String,
}

/// Flatten an Apple-style TTML document into lines (see the module docs).
pub(crate) fn parse_ttml(input: &str) -> Result<TtmlLyrics, String> {
    if input.len() > MAX_TTML_BYTES {
        return Err("better lyrics: lyrics too large".to_string());
    }
    let doc = roxmltree::Document::parse(input)
        .map_err(|_| "better lyrics: lyrics parse failed".to_string())?;
    let Some(body) = doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "body")
    else {
        return Err("better lyrics: no lyrics found".to_string());
    };
    let romanized = transliterations(&doc);
    let translated = translations(&doc);

    struct Read {
        start: Option<u64>,
        line: LyricLine,
        new_stanza: bool,
    }
    let mut lines: Vec<Read> = Vec::new();
    let mut last_block: Option<roxmltree::NodeId> = None;
    for p in body
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "p")
    {
        let mut parts = LineParts::default();
        collect_parts(p, &mut parts);
        let (text, words) = assemble(&parts.pieces);
        if text.is_empty() {
            continue;
        }
        let start = attr(p, "begin")
            .and_then(parse_ttml_time)
            .or_else(|| words.iter().map(|w| w.start_ms).min());
        let block = p
            .ancestors()
            .skip(1)
            .find(|n| n.is_element() && n.tag_name().name() == "div")
            .map(|n| n.id());
        let new_stanza = !lines.is_empty() && block != last_block;
        last_block = block;
        // The head's transliteration keeps its word timing; inline
        // romanization spans are read untimed.
        let (roman, roman_words) = match attr(p, "key").and_then(|k| romanized.get(k).cloned()) {
            Some((r, w)) => (Some(r), w),
            None => (
                Some(collapse_ws(&parts.roman)).filter(|r| !r.is_empty()),
                Vec::new(),
            ),
        };
        let (roman, roman_words) = match roman.filter(|r| *r != text) {
            Some(r) => (Some(r), roman_words),
            None => (None, Vec::new()),
        };
        lines.push(Read {
            start,
            line: LyricLine {
                start_ms: start.unwrap_or(0),
                text,
                words,
                romanized: roman,
                romanized_words: roman_words,
                translations: attr(p, "key")
                    .and_then(|k| translated.get(k).cloned())
                    .unwrap_or_default(),
            },
            new_stanza,
        });
    }
    if lines.is_empty() {
        return Err("better lyrics: no lyrics found".to_string());
    }
    if lines.iter().any(|r| r.start.is_none()) {
        let mut plain = String::new();
        for r in &lines {
            if !plain.is_empty() {
                plain.push('\n');
            }
            if r.new_stanza {
                plain.push('\n');
            }
            plain.push_str(&r.line.text);
        }
        return Ok(TtmlLyrics::Plain(plain));
    }
    lines.sort_by_key(|r| r.line.start_ms);
    let mut out = Vec::with_capacity(lines.len() + 8);
    for r in lines {
        if r.new_stanza {
            out.push(LyricLine {
                start_ms: r.line.start_ms,
                ..Default::default()
            });
        }
        out.push(r.line);
    }
    Ok(TtmlLyrics::Synced(out))
}

/// Translated line texts by `itunes:key`, then language, from the
/// head's `<translations>` (first translation wins per key and
/// language; a translation equal to the line is still kept, the UI
/// drops it).
fn translations(
    doc: &roxmltree::Document<'_>,
) -> HashMap<String, std::collections::BTreeMap<String, String>> {
    let mut out: HashMap<String, std::collections::BTreeMap<String, String>> = HashMap::new();
    for t in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "translation")
    {
        let Some(lang) = t
            .attribute(("http://www.w3.org/XML/1998/namespace", "lang"))
            .or_else(|| attr(t, "lang"))
            .map(str::trim)
            .filter(|l| !l.is_empty())
        else {
            continue;
        };
        for item in t.children().filter(|n| n.is_element()) {
            let Some(key) = attr(item, "for") else {
                continue;
            };
            let mut parts = LineParts::default();
            collect_parts(item, &mut parts);
            let (text, _) = assemble(&parts.pieces);
            if !text.is_empty() {
                out.entry(key.to_string())
                    .or_default()
                    .entry(lang.to_string())
                    .or_insert(text);
            }
        }
    }
    out
}

/// Romanized line text by `itunes:key`, from the head's
/// `<transliterations>` (first transliteration wins per key).
fn transliterations(doc: &roxmltree::Document<'_>) -> HashMap<String, (String, Vec<LyricWord>)> {
    let mut out = HashMap::new();
    for t in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "transliteration")
    {
        for item in t.children().filter(|n| n.is_element()) {
            let Some(key) = attr(item, "for") else {
                continue;
            };
            let mut parts = LineParts::default();
            collect_parts(item, &mut parts);
            let (text, words) = assemble(&parts.pieces);
            if !text.is_empty() {
                out.entry(key.to_string()).or_insert((text, words));
            }
        }
    }
    out
}

/// An attribute by local name, whatever its namespace prefix.
fn attr<'a>(node: roxmltree::Node<'a, '_>, local: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == local)
        .map(|a| a.value())
}

/// All text under `node`, untimed.
fn plain_text(node: roxmltree::Node<'_, '_>) -> String {
    node.descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect()
}

/// Read the sung text under `node` into timed and untimed pieces:
/// background vocals in parentheses, translation spans skipped,
/// romanization spans set aside, `<br/>` as a space.
fn collect_parts(node: roxmltree::Node<'_, '_>, out: &mut LineParts) {
    for child in node.children() {
        if child.is_text() {
            out.pieces.push(Piece {
                text: child.text().unwrap_or_default().to_string(),
                time: None,
            });
            continue;
        }
        if !child.is_element() {
            continue;
        }
        if child.tag_name().name() == "br" {
            out.pieces.push(Piece {
                text: " ".into(),
                time: None,
            });
            continue;
        }
        match attr(child, "role") {
            Some(role) if role.starts_with("x-translation") => {}
            Some(role) if role.starts_with("x-roman") => {
                out.roman.push(' ');
                out.roman.push_str(&plain_text(child));
            }
            Some("x-bg") => {
                let mut bg = LineParts::default();
                collect_parts(child, &mut bg);
                let joined: String = bg.pieces.iter().map(|p| p.text.as_str()).collect();
                let joined = joined.trim();
                if joined.is_empty() {
                    continue;
                }
                let wrap = !joined.starts_with('(');
                out.pieces.push(Piece {
                    text: if wrap { " (".into() } else { " ".into() },
                    time: None,
                });
                out.pieces.extend(bg.pieces);
                if wrap {
                    out.pieces.push(Piece {
                        text: ")".into(),
                        time: None,
                    });
                }
            }
            _ => {
                let begin = attr(child, "begin").and_then(parse_ttml_time);
                let timed_inside = child
                    .descendants()
                    .skip(1)
                    .any(|n| n.is_element() && attr(n, "begin").is_some());
                match begin {
                    Some(start) if !timed_inside => {
                        let end = attr(child, "end")
                            .and_then(parse_ttml_time)
                            .unwrap_or(start)
                            .max(start);
                        out.pieces.push(Piece {
                            text: plain_text(child),
                            time: Some((start, end)),
                        });
                    }
                    _ => collect_parts(child, out),
                }
            }
        }
    }
}

/// Collapse a line's pieces into its display text (whitespace runs to
/// one space, trimmed) and its words. Separators ride on the word before
/// them; untimed text that opens a new token (an opening parenthesis)
/// joins the word after it, any other untimed text the word before.
/// The words' texts always concatenate to the returned text; no timed
/// piece means no words.
fn assemble(pieces: &[Piece]) -> (String, Vec<LyricWord>) {
    // Collapsed output per piece.
    let mut outs: Vec<String> = vec![String::new(); pieces.len()];
    let mut pending_space = false;
    let mut last_out: Option<usize> = None;
    for (i, p) in pieces.iter().enumerate() {
        for c in p.text.chars() {
            if c.is_whitespace() {
                pending_space = true;
                continue;
            }
            if pending_space {
                if let Some(prev) = last_out {
                    outs[prev].push(' ');
                }
                pending_space = false;
            }
            outs[i].push(c);
            last_out = Some(i);
        }
    }
    let text: String = outs.concat();
    if !pieces.iter().any(|p| p.time.is_some()) {
        return (text, Vec::new());
    }
    let mut words: Vec<LyricWord> = Vec::new();
    let mut carry = String::new();
    for (p, out) in pieces.iter().zip(outs) {
        if out.is_empty() {
            continue;
        }
        match p.time {
            Some((start, end)) => {
                let mut text = std::mem::take(&mut carry);
                text.push_str(&out);
                words.push(LyricWord {
                    start_ms: start,
                    end_ms: end.max(start),
                    text,
                });
            }
            None => {
                let opens_token = words.last().is_none_or(|w| w.text.ends_with(' '));
                match words.last_mut() {
                    Some(w) if !opens_token => w.text.push_str(&out),
                    _ => carry.push_str(&out),
                }
            }
        }
    }
    if !carry.is_empty() {
        match words.last_mut() {
            Some(w) => w.text.push_str(&carry),
            None => return (text, Vec::new()),
        }
    }
    (text, words)
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Unison's answer envelope (only the fields we need).
#[cfg(feature = "lyrics")]
#[derive(Debug, serde::Deserialize)]
struct UnisonResponse {
    #[serde(default)]
    data: Option<UnisonRecord>,
}

#[cfg(feature = "lyrics")]
#[derive(Debug, serde::Deserialize)]
struct UnisonRecord {
    #[serde(default)]
    format: String,
    #[serde(default)]
    lyrics: String,
}

/// Fetch lyrics from Better Lyrics (Unison), by YouTube video id plus
/// title/artist/duration hints. One request, 15 s timeout, crate
/// User-Agent. A 404 or an empty record reads as no lyrics.
///
/// Error strings contain only the HTTP status and a short reason; they
/// never include the artist/title.
#[cfg(feature = "lyrics")]
pub async fn fetch_better_lyrics(
    video_id: &str,
    artist: &str,
    title: &str,
    album: Option<&str>,
    duration_secs: u32,
) -> Result<LyricsResult, String> {
    // The full catalog first when it has a session (see
    // `better_lyrics_api`); the open Unison catalog otherwise.
    if let Some(full) =
        crate::better_lyrics_api::fetch_full_catalog(video_id, artist, title, album, duration_secs)
            .await
    {
        return Ok(full);
    }
    let client =
        crate::lyrics_providers::lyrics_client().map_err(|e| format!("better lyrics {e}"))?;
    let url = unison_url(video_id, artist, title, album, duration_secs);
    let response = client.get(url).send().await.map_err(|e| {
        if e.is_timeout() {
            "better lyrics request failed: timeout".to_string()
        } else {
            "better lyrics request failed: transport error".to_string()
        }
    })?;
    let status = response.status();
    if status.as_u16() == 404 {
        return Err("better lyrics: no lyrics found".to_string());
    }
    if !status.is_success() {
        return Err(format!(
            "better lyrics request failed: http {}",
            status.as_u16()
        ));
    }
    let body: UnisonResponse = response
        .json()
        .await
        .map_err(|_| "better lyrics response parse failed".to_string())?;
    let Some(record) = body.data else {
        return Err("better lyrics: no lyrics found".to_string());
    };
    unison_to_result(&record.format, &record.lyrics)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TTML: &str = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" itunes:timing="Word">
  <head><metadata><ttm:agent xml:id="v1" type="person"/></metadata></head>
  <body dur="3:10.000">
    <div itunes:songPart="Verse">
      <p begin="0:01.640" end="0:02.550" ttm:agent="v1"><span begin="0:01.640" end="0:02.100">Hello,</span> <span begin="0:02.100" end="0:02.550">road</span></p>
      <p begin="0:05.200" end="0:07.000"><span begin="0:05.200" end="0:05.600">un</span><span begin="0:05.600" end="0:06.000">der</span> <span begin="0:06.000" end="0:07.000">lights</span><span ttm:role="x-bg"><span begin="0:06.500" end="0:07.000">ooh</span></span></p>
    </div>
    <div>
      <p begin="1:02.5" end="1:04"><span>Second</span> <span ttm:role="x-translation">Segundo</span><span>verse</span></p>
    </div>
  </body>
</tt>"#;

    #[test]
    fn ttml_lines_collapse_words_and_split_stanzas() {
        let TtmlLyrics::Synced(lines) = parse_ttml(TTML).unwrap() else {
            panic!("expected synced lines");
        };
        let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(
            texts,
            ["Hello, road", "under lights (ooh)", "", "Second verse"]
        );
        assert_eq!(lines[0].start_ms, 1_640);
        assert_eq!(lines[1].start_ms, 5_200);
        // The stanza marker shares the next line's timestamp, so it can
        // never steal the highlight from the line before it.
        assert_eq!(lines[2].start_ms, 62_500);
        assert_eq!(lines[3].start_ms, 62_500);
        assert_eq!(crate::line_at(&lines, 62_600), Some(3));
    }

    /// Words of a line as (text, start, end).
    fn words(l: &LyricLine) -> Vec<(&str, u64, u64)> {
        l.words
            .iter()
            .map(|w| (w.text.as_str(), w.start_ms, w.end_ms))
            .collect()
    }

    #[test]
    fn ttml_words_spell_the_line_with_timing() {
        let TtmlLyrics::Synced(lines) = parse_ttml(TTML).unwrap() else {
            panic!("expected synced lines");
        };
        assert_eq!(
            words(&lines[0]),
            [("Hello, ", 1_640, 2_100), ("road", 2_100, 2_550)]
        );
        // Syllables join without a space; the background vocal keeps
        // its parentheses on its own timed word.
        assert_eq!(
            words(&lines[1]),
            [
                ("un", 5_200, 5_600),
                ("der ", 5_600, 6_000),
                ("lights ", 6_000, 7_000),
                ("(ooh)", 6_500, 7_000),
            ]
        );
        // Line-timed only: no words, and stanza markers never have any.
        assert!(lines[2].words.is_empty());
        assert!(lines[3].words.is_empty());
        for l in &lines {
            if !l.words.is_empty() {
                let joined: String = l.words.iter().map(|w| w.text.as_str()).collect();
                assert_eq!(joined, l.text);
            }
        }
    }

    #[test]
    fn ttml_transliterations_land_on_their_lines() {
        let doc = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="http://music.apple.com/lyric-ttml-internal" xmlns:ttm="http://www.w3.org/ns/ttml#metadata">
  <head><metadata><iTunesMetadata xmlns="http://music.apple.com/lyric-ttml-internal">
    <transliterations><transliteration xml:lang="ko-Latn">
      <text for="L1"><span begin="1.0" end="1.5">sa</span><span begin="1.5" end="2.0">rang</span></text>
    </transliteration></transliterations>
  </iTunesMetadata></metadata></head>
  <body><div>
    <p begin="1.0" end="2.0" itunes:key="L1">사랑</p>
    <p begin="3.0" end="4.0" itunes:key="L2">해요<span ttm:role="x-roman">haeyo</span></p>
    <p begin="5.0" end="6.0" itunes:key="L3">love</p>
  </div></body>
</tt>"#;
        let TtmlLyrics::Synced(lines) = parse_ttml(doc).unwrap() else {
            panic!("expected synced lines");
        };
        assert_eq!(lines[0].text, "사랑");
        assert_eq!(lines[0].romanized.as_deref(), Some("sarang"));
        // The transliteration keeps its own word timing.
        let roman: Vec<(&str, u64, u64)> = lines[0]
            .romanized_words
            .iter()
            .map(|w| (w.text.as_str(), w.start_ms, w.end_ms))
            .collect();
        assert_eq!(roman, vec![("sa", 1_000, 1_500), ("rang", 1_500, 2_000)]);
        assert!(
            lines[1].romanized_words.is_empty(),
            "inline romanization is untimed"
        );
        // Inline romanization: set aside, never part of the sung text.
        assert_eq!(lines[1].text, "해요");
        assert_eq!(lines[1].romanized.as_deref(), Some("haeyo"));
        assert_eq!(lines[2].romanized, None);
    }

    #[test]
    fn ttml_translations_land_on_their_lines_by_language() {
        let doc = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:itunes="http://music.apple.com/lyric-ttml-internal">
  <head><metadata><iTunesMetadata xmlns="http://music.apple.com/lyric-ttml-internal">
    <translations>
      <translation xml:lang="en"><text for="L1">Love</text></translation>
      <translation xml:lang="es"><text for="L1">Amor</text><text for="L2">Te quiero</text></translation>
    </translations>
  </iTunesMetadata></metadata></head>
  <body><div>
    <p begin="1.0" end="2.0" itunes:key="L1">사랑</p>
    <p begin="3.0" end="4.0" itunes:key="L2">해요</p>
    <p begin="5.0" end="6.0">love</p>
  </div></body>
</tt>"#;
        let TtmlLyrics::Synced(lines) = parse_ttml(doc).unwrap() else {
            panic!("expected synced lines");
        };
        assert_eq!(
            lines[0].translations.get("en").map(String::as_str),
            Some("Love")
        );
        assert_eq!(
            lines[0].translations.get("es").map(String::as_str),
            Some("Amor")
        );
        assert_eq!(lines[1].translations.len(), 1);
        assert!(lines[2].translations.is_empty(), "no key, no translation");
        // The translation never leaks into the sung text.
        assert_eq!(lines[0].text, "사랑");
    }

    #[test]
    fn ttml_line_begin_falls_back_to_first_word() {
        let doc = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p><span begin="00:00:03.250">a</span> <span begin="00:00:02.000">b</span></p></div></body></tt>"#;
        let TtmlLyrics::Synced(lines) = parse_ttml(doc).unwrap() else {
            panic!("expected synced lines");
        };
        assert_eq!(lines[0].start_ms, 2_000);
    }

    #[test]
    fn untimed_ttml_reads_as_plain() {
        let doc = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p>one</p><p>two</p></div><div><p>three</p></div></body></tt>"#;
        assert_eq!(
            parse_ttml(doc).unwrap(),
            TtmlLyrics::Plain("one\ntwo\n\nthree".to_string())
        );
        let res = unison_to_result("ttml", doc).unwrap();
        assert!(res.synced.is_empty());
        assert_eq!(res.plain, "one\ntwo\n\nthree");
    }

    #[test]
    fn bad_ttml_is_an_error_not_a_panic() {
        assert!(parse_ttml("<tt><body>").is_err());
        assert!(parse_ttml("<tt><body></body></tt>").is_err());
        assert!(unison_to_result("ttml", "not xml").is_err());
    }

    #[test]
    fn ttml_clock_values() {
        assert_eq!(parse_ttml_time("0:01.640"), Some(1_640));
        assert_eq!(parse_ttml_time("4:38.721"), Some(278_721));
        assert_eq!(parse_ttml_time("1:02:03.5"), Some(3_723_500));
        assert_eq!(parse_ttml_time("12.345"), Some(12_345));
        assert_eq!(parse_ttml_time("12.5s"), Some(12_500));
        assert_eq!(parse_ttml_time("250ms"), Some(250));
        assert_eq!(parse_ttml_time("1.5m"), Some(90_000));
        assert_eq!(parse_ttml_time(""), None);
        assert_eq!(parse_ttml_time("1:75.0"), None);
        assert_eq!(parse_ttml_time("1.2:03"), None);
        assert_eq!(parse_ttml_time("abc"), None);
        assert_eq!(parse_ttml_time("1:2:3:4"), None);
    }

    #[test]
    fn richsync_lrc_drops_word_tags() {
        let lrc = "[00:01.00]<00:01.00>Hello <00:01.50>road\n\n[00:04.00]<00:04.00>a <b> c";
        let res = unison_to_result("lrc", lrc).unwrap();
        let texts: Vec<&str> = res.synced.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["Hello road", "", "a <b> c"]);
        assert_eq!(res.synced[0].start_ms, 1_000);
    }

    #[test]
    fn richsync_lrc_keeps_word_timing() {
        let lrc = "[00:01.00]<00:01.00>Hello <00:01.50>road<00:02.00>\n[00:03.00]<00:03.00>open <00:03.40>end\n[00:05.00]plain line";
        let lines = parse_richsync_lrc(lrc);
        assert_eq!(
            words(&lines[0]),
            [("Hello ", 1_000, 1_500), ("road", 1_500, 2_000)]
        );
        // No closing tag: the last word runs to the next line.
        assert_eq!(
            words(&lines[1]),
            [("open ", 3_000, 3_400), ("end", 3_400, 5_000)]
        );
        assert!(lines[2].words.is_empty());
    }

    #[test]
    fn plain_and_unknown_formats() {
        let res = unison_to_result("plain", "  line one\nline two \n").unwrap();
        assert_eq!(res.plain, "line one\nline two");
        assert!(res.synced.is_empty());
        assert!(unison_to_result("plain", "   ").is_err());
        assert!(unison_to_result("srt", "1\n00:00:01,000 --> 00:00:02,000\nx").is_err());
    }

    #[cfg(feature = "lyrics")]
    #[test]
    fn unison_url_encodes_and_omits_empty_album() {
        let url = unison_url("dQw4w9WgXcQ", "Rick Astley", "Never & Ever", Some(""), 213);
        assert_eq!(
            url,
            "https://unison.betterlyrics.org/lyrics?v=dQw4w9WgXcQ&song=Never%20%26%20Ever&artist=Rick%20Astley&duration=213"
        );
        let with_album = unison_url("x", "A", "T", Some("Album 1"), 0);
        assert!(with_album.ends_with("&album=Album%201"));
    }

    /// Live Unison lookup (network). Community data: if this record is
    /// ever removed, swap in any song that has Unison lyrics.
    #[cfg(feature = "lyrics")]
    #[tokio::test]
    #[ignore]
    async fn live_better_lyrics_fetch() {
        let res = fetch_better_lyrics("Xk_vH2uOb2c", "Slayyyter", "hey boyyy", None, 0).await;
        match res {
            Ok(lyrics) => assert!(!lyrics.synced.is_empty(), "expected synced lines"),
            Err(e) => panic!("live Better Lyrics fetch failed: {e}"),
        }
    }
}
