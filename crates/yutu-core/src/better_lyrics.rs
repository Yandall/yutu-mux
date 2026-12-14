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
//! Turnstile token, which only a browser can produce.
//!
//! yutu-mux highlights whole lines, so word timing collapses to its
//! line: every TTML `<p>` becomes one [`LyricLine`] at its `begin`, and
//! each `<div>` (a verse, chorus, ...) is a stanza, separated by the
//! same empty-text markers `parse_lrc` emits for blank LRC lines.
//! Background vocals (`ttm:role="x-bg"`) stay on their line in
//! parentheses; inline translation/romanization spans are dropped.

use crate::lyrics_providers::{parse_lrc, parse_timestamp, LyricLine, LyricsResult};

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
        "lrc" => parse_lrc(&strip_word_tags(lyrics)),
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

    // (start, text, starts a new stanza)
    let mut lines: Vec<(Option<u64>, String, bool)> = Vec::new();
    let mut last_block: Option<roxmltree::NodeId> = None;
    for p in body
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "p")
    {
        let mut text = String::new();
        collect_text(p, &mut text);
        let text = collapse_ws(&text);
        if text.is_empty() {
            continue;
        }
        let start = attr(p, "begin")
            .and_then(parse_ttml_time)
            .or_else(|| first_begin(p));
        let block = p
            .ancestors()
            .skip(1)
            .find(|n| n.is_element() && n.tag_name().name() == "div")
            .map(|n| n.id());
        let new_stanza = !lines.is_empty() && block != last_block;
        last_block = block;
        lines.push((start, text, new_stanza));
    }
    if lines.is_empty() {
        return Err("better lyrics: no lyrics found".to_string());
    }
    if lines.iter().any(|(start, _, _)| start.is_none()) {
        let mut plain = String::new();
        for (_, text, new_stanza) in &lines {
            if !plain.is_empty() {
                plain.push('\n');
            }
            if *new_stanza {
                plain.push('\n');
            }
            plain.push_str(text);
        }
        return Ok(TtmlLyrics::Plain(plain));
    }
    let mut timed: Vec<(u64, String, bool)> = lines
        .into_iter()
        .map(|(start, text, brk)| (start.unwrap_or(0), text, brk))
        .collect();
    timed.sort_by_key(|(start, _, _)| *start);
    let mut out = Vec::with_capacity(timed.len() + 8);
    for (start_ms, text, new_stanza) in timed {
        if new_stanza {
            out.push(LyricLine {
                start_ms,
                text: String::new(),
            });
        }
        out.push(LyricLine { start_ms, text });
    }
    Ok(TtmlLyrics::Synced(out))
}

/// An attribute by local name, whatever its namespace prefix.
fn attr<'a>(node: roxmltree::Node<'a, '_>, local: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == local)
        .map(|a| a.value())
}

/// The earliest `begin` among a line's spans (lines that time only their
/// words).
fn first_begin(p: roxmltree::Node<'_, '_>) -> Option<u64> {
    p.descendants()
        .skip(1)
        .filter(|n| n.is_element())
        .filter_map(|n| attr(n, "begin").and_then(parse_ttml_time))
        .min()
}

/// Append the sung text under `node`: background vocals in parentheses,
/// translation and romanization spans skipped, `<br/>` as a space.
fn collect_text(node: roxmltree::Node<'_, '_>, out: &mut String) {
    for child in node.children() {
        if child.is_text() {
            out.push_str(child.text().unwrap_or_default());
            continue;
        }
        if !child.is_element() {
            continue;
        }
        if child.tag_name().name() == "br" {
            out.push(' ');
            continue;
        }
        match attr(child, "role") {
            Some(role) if role.starts_with("x-translation") || role.starts_with("x-roman") => {}
            Some("x-bg") => {
                let mut bg = String::new();
                collect_text(child, &mut bg);
                let bg = collapse_ws(&bg);
                if bg.is_empty() {
                    continue;
                }
                if !out.ends_with(char::is_whitespace) && !out.is_empty() {
                    out.push(' ');
                }
                if bg.starts_with('(') {
                    out.push_str(&bg);
                } else {
                    out.push('(');
                    out.push_str(&bg);
                    out.push(')');
                }
            }
            _ => collect_text(child, out),
        }
    }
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
