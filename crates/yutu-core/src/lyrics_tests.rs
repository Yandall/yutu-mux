//! lyrics_tests: moved from lyrics_providers.rs (no behavior change).

#[allow(unused_imports)]
use super::lyrics_providers::*;
#[allow(unused_imports)]
use super::*;
#[test]
fn parse_lrc_keeps_stanza_breaks_as_markers() {
    let lines = parse_lrc("[00:01.00]one\n[00:05.00]two\n\n[00:09.00]three\n");
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[2].text, "");
    assert_eq!(lines[2].start_ms, lines[3].start_ms);
    // Markers never steal the highlight.
    assert_eq!(line_at(&lines, 9_000), Some(3));
    assert_eq!(line_at(&lines, 5_000), Some(1));
}

fn tagged(start_ms: u64, text: &str) -> LyricLine {
    LyricLine {
        start_ms,
        text: text.to_owned(),
        ..Default::default()
    }
}

#[test]
fn lrc_single_line_basic() {
    let lines = parse_lrc("[00:12.34]Hello\n");
    assert_eq!(lines, vec![tagged(12_340, "Hello")]);
}

#[test]
fn lrc_multi_tag_line_emits_one_per_timestamp() {
    let lines = parse_lrc("[00:01.00][00:02.00]Hello");
    assert_eq!(lines, vec![tagged(1_000, "Hello"), tagged(2_000, "Hello")]);
}

#[test]
fn lrc_metadata_tags_skipped() {
    let input =
        "[ar:Artist]\n[ti:Title]\n[al:Album]\n[length: 03:45]\n[by:someone]\n[00:10.00]Real line\n";
    let lines = parse_lrc(input);
    assert_eq!(lines, vec![tagged(10_000, "Real line")]);
}

#[test]
fn lrc_two_vs_three_digit_fractions() {
    let lines = parse_lrc("[00:01.23]two\n[00:02.456]three\n");
    assert_eq!(lines, vec![tagged(1_230, "two"), tagged(2_456, "three")]);
}

#[test]
fn lrc_bare_mm_ss_without_fraction() {
    let lines = parse_lrc("[01:23]No fraction\n");
    assert_eq!(lines, vec![tagged(83_000, "No fraction")]);
}

#[test]
fn lrc_unsorted_input_gets_sorted() {
    let lines = parse_lrc("[00:30.00]third\n[00:10.00]first\n[00:20.00]second\n");
    assert_eq!(
        lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(),
        vec!["first", "second", "third"]
    );
    assert!(lines.windows(2).all(|w| w[0].start_ms <= w[1].start_ms));
}

#[test]
fn lrc_garbage_lines_skipped() {
    let input = "no tags here\n[bad]nope\n[00:xx.yy]bad time\n[00:10.0]one digit frac\n[00:70.00]bad seconds\n[00:10.00]\n[00:11.00]   \n[00:12.00]Good\n";
    let lines = parse_lrc(input);
    assert_eq!(lines, vec![tagged(12_000, "Good")]);
}

#[test]
fn lrc_empty_input_gives_empty_vec() {
    assert!(parse_lrc("").is_empty());
    assert!(parse_lrc("\n   \n").is_empty());
}

#[test]
fn lrc_colon_fraction_separator_accepted() {
    let lines = parse_lrc("[00:01:23]colon frac\n");
    assert_eq!(lines, vec![tagged(1_230, "colon frac")]);
}

#[test]
fn line_at_before_first_is_none() {
    let lines = vec![tagged(1_000, "a"), tagged(2_000, "b")];
    assert_eq!(line_at(&lines, 0), None);
    assert_eq!(line_at(&lines, 999), None);
}

#[test]
fn line_at_exact_hit() {
    let lines = vec![tagged(1_000, "a"), tagged(2_000, "b")];
    assert_eq!(line_at(&lines, 1_000), Some(0));
    assert_eq!(line_at(&lines, 2_000), Some(1));
}

#[test]
fn line_at_between_lines() {
    let lines = vec![tagged(1_000, "a"), tagged(2_000, "b"), tagged(3_000, "c")];
    assert_eq!(line_at(&lines, 1_500), Some(0));
    assert_eq!(line_at(&lines, 2_999), Some(1));
}

#[test]
fn line_at_past_end_gives_last() {
    let lines = vec![tagged(1_000, "a"), tagged(2_000, "b")];
    assert_eq!(line_at(&lines, 2_001), Some(1));
    assert_eq!(line_at(&lines, u64::MAX), Some(1));
}

#[test]
fn line_at_empty_slice_is_none() {
    assert_eq!(line_at(&[], 10_000), None);
}

#[test]
fn lyrics_result_offline_shape() {
    let r = LyricsResult {
        plain: "line one\nline two".to_owned(),
        synced: vec![tagged(1_000, "line one"), tagged(2_000, "line two")],
        instrumental: false,
    };
    assert!(!r.plain.is_empty());
    assert_eq!(r.synced.len(), 2);
    assert!(!r.instrumental);

    let inst = LyricsResult {
        plain: "[Instrumental]".to_owned(),
        synced: Vec::new(),
        instrumental: true,
    };
    assert_eq!(inst.plain, "[Instrumental]");
    assert!(inst.synced.is_empty());
    assert!(inst.instrumental);
}

#[cfg(feature = "lyrics")]
#[test]
fn lrclib_url_omits_empty_album() {
    let with_album = lrclib_url("The Beatles", "Yesterday", Some("Help!"), 125);
    assert!(with_album.contains("album_name=Help%21"));
    assert!(with_album.contains("artist_name=The%20Beatles"));
    let no_album = lrclib_url("A", "T", None, 200);
    assert!(!no_album.contains("album_name"));
    let empty_album = lrclib_url("A", "T", Some(""), 200);
    assert!(!empty_album.contains("album_name"));
}

#[test]
fn lyrics_provider_labels_and_cycle() {
    assert_eq!(LyricsProvider::Lrclib.label(), "LRCLIB");
    assert_eq!(LyricsProvider::YouTubeMusic.label(), "YouTube Music");
    assert_eq!(LyricsProvider::parse("lrclib"), LyricsProvider::Lrclib);
    assert_eq!(LyricsProvider::parse("YTM"), LyricsProvider::YouTubeMusic);
    assert_eq!(
        LyricsProvider::parse("youtube music"),
        LyricsProvider::YouTubeMusic
    );
    assert_eq!(LyricsProvider::parse("bogus"), LyricsProvider::Lrclib);
    assert_eq!(LyricsProvider::BetterLyrics.label(), "Better Lyrics");
    assert_eq!(
        LyricsProvider::parse("betterlyrics"),
        LyricsProvider::BetterLyrics
    );
    assert_eq!(LyricsProvider::Lrclib.next(), LyricsProvider::BetterLyrics);
    assert_eq!(
        LyricsProvider::BetterLyrics.next(),
        LyricsProvider::YouTubeMusic
    );
    assert_eq!(LyricsProvider::YouTubeMusic.next(), LyricsProvider::Lrclib);
    assert_eq!(LyricsProvider::Lrclib.prev(), LyricsProvider::YouTubeMusic);
    assert_eq!(
        LyricsProvider::YouTubeMusic.prev(),
        LyricsProvider::BetterLyrics
    );
    for p in LyricsProvider::all() {
        assert_eq!(p.next().prev(), p);
        assert_eq!(LyricsProvider::parse(p.as_pref()), p);
    }
    assert_eq!(LyricsProvider::Lrclib.as_pref(), "lrclib");
    assert_eq!(LyricsProvider::YouTubeMusic.as_pref(), "youtubemusic");
}

#[test]
fn normalize_strips_versions_and_credits() {
    assert_eq!(
        normalize_for_match("Bohemian Rhapsody (Remastered 2011)"),
        "bohemian rhapsody"
    );
    assert_eq!(
        normalize_for_match("Yesterday - Remastered 2009"),
        "yesterday"
    );
    assert_eq!(
        normalize_for_match("Blinding Lights feat. Rosalia"),
        "blinding lights"
    );
    assert_eq!(
        normalize_for_match("Dance With Somebody"),
        "dance with somebody"
    );
    assert_eq!(normalize_for_match("  Hello,  World! "), "hello world");
    assert_eq!(normalize_for_match(""), "");
}

#[test]
fn score_prefers_exact_then_duration() {
    let query = MatchQuery {
        artist: "The Beatles",
        title: "Yesterday",
        album: Some("Help!"),
        duration: 125,
    };
    let score = |track_name: &str, artist_name: &str, album_name: &str, duration: u32| {
        score_candidate(
            &MatchCandidate {
                track_name,
                artist_name,
                album_name,
                duration,
            },
            &query,
        )
    };
    let exact = score("Yesterday", "The Beatles", "Help!", 125);
    let remaster = score("Yesterday - Remastered 2009", "The Beatles", "Help!", 125);
    let wrong_artist = score("Yesterday", "Some Cover Band", "Covers", 125);
    let wrong_song = score("Yellow Submarine", "The Beatles", "Help!", 125);
    assert!(exact >= remaster);
    assert!(remaster > wrong_artist);
    assert!(wrong_artist > wrong_song);
    // Duration distance still ranks: same title, closer duration wins.
    let near = score("Yesterday", "The Beatles", "Help!", 126);
    let far = score("Yesterday", "The Beatles", "Help!", 200);
    assert!(near > far);
}

#[test]
fn ytm_lines_join_to_plain() {
    let ok = ytm_lyrics_to_result(vec!["  hello ".into(), "".into(), "world".into()])
        .expect("lines join");
    assert_eq!(ok.plain, "hello\nworld");
    assert!(ok.synced.is_empty());
    assert!(!ok.instrumental);
    assert!(ytm_lyrics_to_result(vec!["  ".into()]).is_err());
}

#[test]
fn ytm_timed_lines_keep_sync() {
    let timed = vec![
        tagged(5_000, "second"),
        tagged(1_000, "first"),
        tagged(2_000, "  "),
    ];
    let ok = ytm_timed_to_result(timed).expect("timed join");
    assert_eq!(ok.plain, "first\nsecond");
    assert_eq!(ok.synced.len(), 2);
    assert_eq!(ok.synced[0].start_ms, 1_000);
    assert!(!ok.instrumental);
    assert!(ytm_timed_to_result(vec![]).is_err());
}

#[cfg(feature = "lyrics")]
#[tokio::test]
#[ignore]
async fn live_lrclib_beatles_yesterday() {
    let res = fetch_lrclib("The Beatles", "Yesterday", Some("Help!"), 125).await;
    match res {
        Ok(lyrics) => assert!(
            !lyrics.plain.trim().is_empty(),
            "expected non-empty plain lyrics for LRCLIB lookup"
        ),
        Err(e) => panic!("live LRCLIB fetch failed: {e}"),
    }
}

#[test]
fn sung_levels_sweep_a_soft_edge_through_the_current_word() {
    let line = LyricLine {
        start_ms: 1_000,
        text: "Hello road".into(),
        words: vec![
            LyricWord {
                start_ms: 1_000,
                end_ms: 2_000,
                text: "Hello ".into(),
            },
            LyricWord {
                start_ms: 2_000,
                end_ms: 2_400,
                text: "road".into(),
            },
        ],
        romanized: None,
        romanized_words: Vec::new(),
        ..Default::default()
    };
    let at = |ms| line.sung_levels(ms, 2.0, 300.0).unwrap();
    assert_eq!(at(500).len(), 10, "one level per char");
    // Before and at the word's start: fully dim.
    assert!(at(500).iter().all(|l| *l == 0.0));
    assert!(at(1_000).iter().all(|l| *l == 0.0));
    // Mid-word: lit behind the edge, dim ahead, a gradient between.
    let mid = at(1_500);
    assert_eq!(mid[0], 1.0);
    assert!(mid[2] > 0.0 && mid[2] < 1.0, "edge on the middle letter");
    assert_eq!(mid[4], 0.0);
    assert!(mid.windows(2).take(4).all(|w| w[0] >= w[1]), "monotonic");
    // It moves every millisecond: no steps.
    assert!(at(1_510)[2] > mid[2]);
    // The space follows its letter; the next word is still dim.
    assert_eq!(mid[5], mid[4]);
    assert!(at(1_900)[6..].iter().all(|l| *l == 0.0));
    // The last letter finishes softly just after the word; long after,
    // everything is lit.
    assert!(at(2_000)[4] < 1.0);
    assert!(at(2_200)[..6].iter().all(|l| *l == 1.0));
    assert!(at(9_000).iter().all(|l| *l == 1.0));
    // A short, fast word never flashes on: at its end it is still
    // fading in, and it takes the minimum fade to light fully.
    let quick = LyricLine {
        start_ms: 0,
        text: "I".into(),
        words: vec![LyricWord {
            start_ms: 0,
            end_ms: 80,
            text: "I".into(),
        }],
        romanized: None,
        romanized_words: Vec::new(),
        ..Default::default()
    };
    let lit = |ms| quick.sung_levels(ms, 2.0, 300.0).unwrap()[0];
    assert!(lit(80) < 0.3, "not lit at the end of an 80ms word");
    assert!(lit(150) > lit(80) && lit(150) < 1.0);
    assert_eq!(lit(300), 1.0);
    let untimed = LyricLine {
        start_ms: 0,
        text: "x".into(),
        ..Default::default()
    };
    assert_eq!(untimed.sung_levels(10, 2.0, 300.0), None);
}

#[test]
fn lyric_line_extras_stay_optional_on_disk() {
    let old: LyricLine = serde_json::from_str(r#"{"start_ms":5,"text":"a"}"#).unwrap();
    assert!(old.words.is_empty() && old.romanized.is_none());
    let json = serde_json::to_string(&old).unwrap();
    assert_eq!(json, r#"{"start_ms":5,"text":"a"}"#);
}

#[test]
fn romanized_words_fill_like_the_line() {
    let line = LyricLine {
        start_ms: 0,
        text: "사랑".into(),
        romanized: Some("sarang".into()),
        romanized_words: vec![
            LyricWord {
                start_ms: 0,
                end_ms: 400,
                text: "sa".into(),
            },
            LyricWord {
                start_ms: 400,
                end_ms: 1_000,
                text: "rang".into(),
            },
        ],
        ..Default::default()
    };
    assert_eq!(
        line.sung_levels(500, 1.0, 0.0),
        None,
        "the line itself is untimed"
    );
    let levels = line.romanized_sung_levels(500, 1.0, 0.0).unwrap();
    assert_eq!(levels.len(), 6);
    assert_eq!(levels[0], 1.0);
    assert_eq!(levels[5], 0.0);
    // Old disk entries (no field) still load.
    let old: LyricLine =
        serde_json::from_str(r#"{"start_ms":1,"text":"a","romanized":"b"}"#).unwrap();
    assert!(old.romanized_words.is_empty());
}
