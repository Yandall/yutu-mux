//! Discord Rich Presence: "Listening to" the current song.
//!
//! Opt-in (the UI calls [`set_enabled`] from the `discord_presence`
//! pref). A helper thread samples the shared [`MprisPlayer`] state 1 Hz,
//! like the media drivers, and talks to the local Discord client over
//! its IPC socket (no Discord SDK, no network):
//!
//! * Unix: `discord-ipc-{0..9}` under `$XDG_RUNTIME_DIR`, `$TMPDIR`,
//!   `$TMP`, `$TEMP` or `/tmp`, plus the Flatpak and Snap sub-folders.
//! * Windows: the `\\.\pipe\discord-ipc-{0..9}` named pipe.
//!
//! Wire format: each frame is `op: u32 LE`, `len: u32 LE`, then `len`
//! bytes of JSON. Handshake (op 0) sends the client id, then
//! `SET_ACTIVITY` commands go as op 1 frames; Discord answers every
//! command, and the answer is read back so the socket never fills.
//!
//! Rules ([`PresencePolicy`]): playing shows the song with start/end
//! timestamps (Discord draws the progress bar); pause, stop or an empty
//! queue clears it after [`CLEAR_GRACE`] (track changes briefly leave
//! `Playing`); seeks re-push once the timeline drifts past
//! [`DRIFT_SECS`]; pushes are spaced by [`MIN_PUSH_GAP`] to stay under
//! Discord's rate limit. Turning the switch off closes the socket,
//! which drops the presence at once. Discord not running is normal:
//! the thread retries every [`RECONNECT_EVERY`] without logging.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::mpris::{MprisPlayer, PlaybackStatus, SharedPlayer};

/// The yutu-mux application registered with Discord (its name is the
/// "Listening to ..." line).
pub const DISCORD_CLIENT_ID: &str = "1586461955269328899";

/// Env override for the client id (testing with another application).
pub const CLIENT_ID_ENV: &str = "YUTU_DISCORD_CLIENT_ID";

/// How long playback must stay off before the presence is cleared.
pub const CLEAR_GRACE: Duration = Duration::from_secs(5);

/// A timeline moved by more than this (a seek) is pushed again.
pub const DRIFT_SECS: i64 = 3;

/// Shortest gap between two pushes (Discord allows 5 per 20s).
pub const MIN_PUSH_GAP: Duration = Duration::from_secs(4);

/// How often a missing Discord client is looked for again.
pub const RECONNECT_EVERY: Duration = Duration::from_secs(15);

/// Longest text Discord takes in `details`, `state` and `large_text`.
const MAX_TEXT: usize = 128;
/// Longest image URL Discord takes in `large_image`.
const MAX_IMAGE_URL: usize = 256;

/// Frame opcodes.
const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;
const OP_PING: u32 = 3;
const OP_PONG: u32 = 4;

/// Whether the user turned the presence on (written by the UI).
static ENABLED: AtomicBool = AtomicBool::new(false);

/// Turn the presence on or off. Cheap (one atomic store); the thread
/// picks the change up on its next pass.
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// Whether the presence is on.
#[must_use]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// The song card shown on Discord.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Presence {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art_url: String,
    pub video_id: String,
    /// Unix seconds the song (virtually) started at: now minus position.
    pub start: i64,
    /// Unix seconds it ends at (`None` when the length is unknown).
    pub end: Option<i64>,
}

impl Presence {
    /// The card for the shared state at unix second `now`, or `None`
    /// when nothing is playing.
    #[must_use]
    pub fn from_player(player: &MprisPlayer, now: i64) -> Option<Self> {
        let t = player.now_playing();
        if player.status() != PlaybackStatus::Playing || t.track_id.is_empty() {
            return None;
        }
        let pos = player.position_secs();
        let pos = if pos.is_finite() {
            pos.clamp(0.0, 86_400.0) as i64
        } else {
            0
        };
        let start = now - pos;
        Some(Self {
            title: t.title.clone(),
            artist: t.artist.clone(),
            album: t.album.clone(),
            art_url: t.art_url.clone(),
            video_id: t.track_id.clone(),
            start,
            end: (t.length_secs > 0).then(|| start + i64::from(t.length_secs)),
        })
    }

    /// Same song on the same timeline (within [`DRIFT_SECS`]).
    fn same_as(&self, other: &Self) -> bool {
        self.video_id == other.video_id
            && self.title == other.title
            && self.artist == other.artist
            && self.art_url == other.art_url
            && (self.start - other.start).abs() <= DRIFT_SECS
    }

    /// The Discord activity object: "Listening to" with the song as the
    /// status line, artist below, cover art, timestamps (milliseconds)
    /// and a link to the song.
    #[must_use]
    pub fn activity(&self) -> Value {
        let mut activity = json!({
            "type": 2,
            // Member list reads "Listening to <title>" (not the app name).
            "status_display_type": 2,
            "details": discord_text(&self.title),
            "timestamps": match self.end {
                Some(end) => json!({ "start": self.start * 1000, "end": end * 1000 }),
                None => json!({ "start": self.start * 1000 }),
            },
            "instance": false,
        });
        if let Some(state) = optional_text(&self.artist) {
            activity["state"] = state.into();
        }
        let image_ok = self.art_url.starts_with("https://") && self.art_url.len() <= MAX_IMAGE_URL;
        if image_ok {
            let mut assets = json!({ "large_image": self.art_url });
            if let Some(album) = optional_text(&self.album) {
                assets["large_text"] = album.into();
            }
            activity["assets"] = assets;
        }
        if is_video_id(&self.video_id) {
            activity["buttons"] = json!([{
                "label": "Play on YouTube Music",
                "url": format!("https://music.youtube.com/watch?v={}", self.video_id),
            }]);
        }
        activity
    }
}

/// Discord wants 2..=128 characters: cut long text, pad a single
/// character with an invisible blank (Discord trims plain spaces).
fn discord_text(s: &str) -> String {
    let s = s.trim();
    if s.is_empty() {
        return "yutu-mux".into();
    }
    let mut out: String = s.chars().take(MAX_TEXT).collect();
    if out.chars().count() < 2 {
        out.push('\u{2800}');
    }
    out
}

/// Like [`discord_text`], but empty text is left out.
fn optional_text(s: &str) -> Option<String> {
    (!s.trim().is_empty()).then(|| discord_text(s))
}

/// YouTube video ids are 11 URL-safe characters (no URL injection).
fn is_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// What the thread should do this pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Nothing to change.
    Keep,
    /// Show this card.
    Show(Presence),
    /// Clear the card (connection stays).
    Clear,
    /// Switch off: close the connection.
    Disconnect,
}

/// Pure push decision, separated from the socket for tests.
#[derive(Debug, Default)]
pub struct PresencePolicy {
    /// What Discord shows now (`None`: nothing).
    shown: Option<Presence>,
    /// Last push instant (rate limit).
    last_push: Option<Instant>,
    /// Last instant a song was playing.
    last_playing: Option<Instant>,
}

impl PresencePolicy {
    /// Decide for the wanted card (`None` when nothing plays) at `now`.
    pub fn decide(&mut self, enabled: bool, want: Option<Presence>, now: Instant) -> Action {
        if !enabled {
            let was = self.shown.take().is_some() || self.last_push.is_some();
            self.last_push = None;
            self.last_playing = None;
            return if was {
                Action::Disconnect
            } else {
                Action::Keep
            };
        }
        let spaced = self
            .last_push
            .is_none_or(|t| now.saturating_duration_since(t) >= MIN_PUSH_GAP);
        match want {
            Some(p) => {
                self.last_playing = Some(now);
                if self.shown.as_ref().is_some_and(|s| s.same_as(&p)) || !spaced {
                    return Action::Keep;
                }
                self.last_push = Some(now);
                self.shown = Some(p.clone());
                Action::Show(p)
            }
            None => {
                let in_grace = self
                    .last_playing
                    .is_some_and(|t| now.saturating_duration_since(t) < CLEAR_GRACE);
                if self.shown.is_none() || in_grace || !spaced {
                    return Action::Keep;
                }
                self.last_push = Some(now);
                self.shown = None;
                Action::Clear
            }
        }
    }

    /// The connection dropped: Discord shows nothing any more, so the
    /// next pass pushes the current card again.
    pub fn lost(&mut self) {
        self.shown = None;
        self.last_push = None;
    }
}

/// Encode one IPC frame.
#[must_use]
pub fn encode_frame(op: u32, payload: &Value) -> Vec<u8> {
    let body = payload.to_string().into_bytes();
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&op.to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// Decode a frame header: `(op, len)`.
#[must_use]
pub fn decode_header(header: [u8; 8]) -> (u32, u32) {
    let op = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    (op, len)
}

/// The `SET_ACTIVITY` command (`activity: None` clears).
#[must_use]
pub fn set_activity(pid: u32, activity: Option<Value>, nonce: u64) -> Value {
    json!({
        "cmd": "SET_ACTIVITY",
        "args": { "pid": pid, "activity": activity },
        "nonce": nonce.to_string(),
    })
}

/// Candidate socket paths, most likely first. `env` reads a variable.
#[cfg(unix)]
#[must_use]
pub fn socket_paths(env: impl Fn(&str) -> Option<String>) -> Vec<std::path::PathBuf> {
    let mut dirs: Vec<String> = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
        .iter()
        .filter_map(|k| env(k).filter(|v| !v.is_empty()))
        .collect();
    dirs.push("/tmp".into());
    dirs.dedup();
    // Desktop client, Flatpak Discord, Snap Discord, Flatpak Vesktop.
    let subs = [
        "",
        "app/com.discordapp.Discord/",
        "snap.discord/",
        ".flatpak/dev.vencord.Vesktop/xdg-run/",
    ];
    let mut out = Vec::new();
    for dir in &dirs {
        for sub in subs {
            for n in 0..10 {
                out.push(std::path::Path::new(dir).join(format!("{sub}discord-ipc-{n}")));
            }
        }
    }
    out
}

/// One open IPC connection.
struct Ipc {
    #[cfg(unix)]
    stream: std::os::unix::net::UnixStream,
    #[cfg(windows)]
    stream: std::fs::File,
    nonce: u64,
}

impl Ipc {
    /// Find a running Discord client and shake hands.
    fn connect(client_id: &str) -> Result<Self, String> {
        let stream = Self::open()?;
        let mut ipc = Self { stream, nonce: 0 };
        ipc.write(OP_HANDSHAKE, &json!({ "v": 1, "client_id": client_id }))?;
        let (op, reply) = ipc.read()?;
        if op == OP_CLOSE || reply.get("evt").and_then(Value::as_str) != Some("READY") {
            return Err(format!("handshake refused: {reply}"));
        }
        Ok(ipc)
    }

    #[cfg(unix)]
    fn open() -> Result<std::os::unix::net::UnixStream, String> {
        let paths = socket_paths(|k| std::env::var(k).ok());
        for path in paths {
            if let Ok(stream) = std::os::unix::net::UnixStream::connect(&path) {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
                return Ok(stream);
            }
        }
        Err("Discord is not running".into())
    }

    #[cfg(windows)]
    fn open() -> Result<std::fs::File, String> {
        for n in 0..10 {
            let path = format!(r"\\.\pipe\discord-ipc-{n}");
            if let Ok(f) = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
            {
                return Ok(f);
            }
        }
        Err("Discord is not running".into())
    }

    fn write(&mut self, op: u32, payload: &Value) -> Result<(), String> {
        use std::io::Write;
        self.stream
            .write_all(&encode_frame(op, payload))
            .map_err(|e| e.to_string())
    }

    /// Read one frame, answering pings on the way.
    fn read(&mut self) -> Result<(u32, Value), String> {
        use std::io::Read;
        loop {
            let mut header = [0u8; 8];
            self.stream
                .read_exact(&mut header)
                .map_err(|e| e.to_string())?;
            let (op, len) = decode_header(header);
            if len > 1 << 20 {
                return Err(format!("frame too large: {len}"));
            }
            let mut body = vec![0u8; len as usize];
            self.stream
                .read_exact(&mut body)
                .map_err(|e| e.to_string())?;
            let value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            if op == OP_PING {
                self.write(OP_PONG, &value)?;
                continue;
            }
            return Ok((op, value));
        }
    }

    /// Send `SET_ACTIVITY` and read Discord's answer.
    fn set(&mut self, activity: Option<Value>) -> Result<(), String> {
        self.nonce += 1;
        let cmd = set_activity(std::process::id(), activity, self.nonce);
        self.write(OP_FRAME, &cmd)?;
        let (op, reply) = self.read()?;
        if op == OP_CLOSE {
            return Err(format!("closed: {reply}"));
        }
        if reply.get("evt").and_then(Value::as_str) == Some("ERROR") {
            // A refused card (bad field): log it, keep the connection.
            yutu_core::app_log::warn("discord", format_args!("activity refused: {reply}"));
        }
        Ok(())
    }
}

/// Spawn the presence thread. Best effort: failures log and the app
/// plays on.
pub fn spawn(state: SharedPlayer) {
    let client_id = std::env::var(CLIENT_ID_ENV)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| DISCORD_CLIENT_ID.to_string());
    let spawned = std::thread::Builder::new()
        .name("discord-presence".into())
        .spawn(move || run(&state, client_id.trim()));
    if let Err(e) = spawned {
        yutu_core::app_log::warn("discord", format_args!("thread: {e}"));
    }
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn run(state: &SharedPlayer, client_id: &str) {
    let mut policy = PresencePolicy::default();
    let mut ipc: Option<Ipc> = None;
    let mut last_try: Option<Instant> = None;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let now = Instant::now();
        let on = enabled();
        let want = {
            let player = state.lock().unwrap_or_else(|poison| poison.into_inner());
            Presence::from_player(&player, unix_now())
        };
        // Connect only once there is a song to show.
        if on && ipc.is_none() && want.is_some() {
            let due = last_try.is_none_or(|t| now.saturating_duration_since(t) >= RECONNECT_EVERY);
            if due {
                last_try = Some(now);
                match Ipc::connect(client_id) {
                    Ok(c) => {
                        yutu_core::app_log::info("discord", "connected");
                        policy.lost();
                        ipc = Some(c);
                    }
                    Err(_) => continue,
                }
            } else {
                continue;
            }
        }
        let result = match policy.decide(on, want, now) {
            Action::Keep => Ok(()),
            Action::Disconnect => {
                ipc = None;
                last_try = None;
                Ok(())
            }
            Action::Show(p) => ipc.as_mut().map_or(Ok(()), |c| c.set(Some(p.activity()))),
            Action::Clear => ipc.as_mut().map_or(Ok(()), |c| c.set(None)),
        };
        if let Err(e) = result {
            yutu_core::app_log::info("discord", format_args!("disconnected: {e}"));
            ipc = None;
            policy.lost();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NowPlaying;

    fn player(status: PlaybackStatus, pos: f64) -> MprisPlayer {
        let mut p = MprisPlayer::new(NowPlaying::default(), status, 0.8);
        p.update_track(NowPlaying {
            title: "Song".into(),
            artist: "Band".into(),
            album: "Record".into(),
            track_id: "F8qqWkmtCG0".into(),
            length_secs: 200,
            art_url: "https://lh3.googleusercontent.com/x=w544".into(),
        });
        p.set_position(pos);
        p
    }

    fn card(start: i64) -> Presence {
        Presence::from_player(&player(PlaybackStatus::Playing, 0.0), start).unwrap()
    }

    #[test]
    fn playing_song_maps_to_a_timed_card() {
        let p = Presence::from_player(&player(PlaybackStatus::Playing, 30.0), 1_000).unwrap();
        assert_eq!(p.start, 970);
        assert_eq!(p.end, Some(1_170));
        let a = p.activity();
        assert_eq!(a["type"], 2);
        assert_eq!(a["details"], "Song");
        assert_eq!(a["state"], "Band");
        assert_eq!(a["assets"]["large_text"], "Record");
        assert_eq!(a["timestamps"]["start"], 970_000);
        assert_eq!(a["timestamps"]["end"], 1_170_000);
        assert_eq!(
            a["buttons"][0]["url"],
            "https://music.youtube.com/watch?v=F8qqWkmtCG0"
        );
    }

    #[test]
    fn paused_or_empty_shows_nothing() {
        assert!(Presence::from_player(&player(PlaybackStatus::Paused, 5.0), 9).is_none());
        let idle = MprisPlayer::new(NowPlaying::default(), PlaybackStatus::Playing, 0.8);
        assert!(Presence::from_player(&idle, 9).is_none());
    }

    #[test]
    fn text_is_fitted_to_discord_limits() {
        assert_eq!(discord_text("a"), "a\u{2800}");
        assert_eq!(discord_text("   "), "yutu-mux");
        assert_eq!(discord_text(&"x".repeat(300)).chars().count(), MAX_TEXT);
        assert_eq!(optional_text(""), None);
    }

    #[test]
    fn odd_art_and_ids_are_left_out() {
        let mut p = card(0);
        p.art_url = format!("https://x/{}", "a".repeat(300));
        p.video_id = "not an id&x=1".into();
        p.end = None;
        let a = p.activity();
        assert!(a.get("assets").is_none());
        assert!(a.get("buttons").is_none());
        assert!(a["timestamps"].get("end").is_none());
    }

    #[test]
    fn policy_shows_then_keeps_the_same_song() {
        let mut pol = PresencePolicy::default();
        let t0 = Instant::now();
        assert_eq!(
            pol.decide(true, Some(card(100)), t0),
            Action::Show(card(100))
        );
        // Same timeline a few seconds later (clock jitter): no push.
        let later = t0 + Duration::from_secs(10);
        assert_eq!(pol.decide(true, Some(card(101)), later), Action::Keep);
    }

    #[test]
    fn policy_repushes_seeks_spaced_by_the_rate_limit() {
        let mut pol = PresencePolicy::default();
        let t0 = Instant::now();
        pol.decide(true, Some(card(100)), t0);
        // A seek right away waits for the gap...
        let soon = t0 + Duration::from_secs(1);
        assert_eq!(pol.decide(true, Some(card(160)), soon), Action::Keep);
        // ...then goes out.
        let after = t0 + MIN_PUSH_GAP;
        assert_eq!(
            pol.decide(true, Some(card(160)), after),
            Action::Show(card(160))
        );
    }

    #[test]
    fn policy_clears_after_the_grace_only() {
        let mut pol = PresencePolicy::default();
        let t0 = Instant::now();
        pol.decide(true, Some(card(100)), t0);
        // Track change gap: still shown.
        assert_eq!(
            pol.decide(true, None, t0 + Duration::from_secs(2)),
            Action::Keep
        );
        let paused = t0 + CLEAR_GRACE + Duration::from_secs(1);
        assert_eq!(pol.decide(true, None, paused), Action::Clear);
        assert_eq!(pol.decide(true, None, paused + MIN_PUSH_GAP), Action::Keep);
    }

    #[test]
    fn switching_off_disconnects_once() {
        let mut pol = PresencePolicy::default();
        let t0 = Instant::now();
        assert_eq!(pol.decide(false, Some(card(1)), t0), Action::Keep);
        pol.decide(true, Some(card(1)), t0);
        assert_eq!(pol.decide(false, Some(card(1)), t0), Action::Disconnect);
        assert_eq!(pol.decide(false, Some(card(1)), t0), Action::Keep);
        // Back on: shown again straight away.
        assert_eq!(pol.decide(true, Some(card(1)), t0), Action::Show(card(1)));
    }

    #[test]
    fn lost_connection_repushes() {
        let mut pol = PresencePolicy::default();
        let t0 = Instant::now();
        pol.decide(true, Some(card(1)), t0);
        pol.lost();
        assert_eq!(pol.decide(true, Some(card(1)), t0), Action::Show(card(1)));
    }

    #[test]
    fn frames_round_trip() {
        let payload = json!({ "v": 1, "client_id": "42" });
        let bytes = encode_frame(OP_HANDSHAKE, &payload);
        let header: [u8; 8] = bytes[..8].try_into().unwrap();
        let (op, len) = decode_header(header);
        assert_eq!(op, OP_HANDSHAKE);
        assert_eq!(len as usize, bytes.len() - 8);
        let back: Value = serde_json::from_slice(&bytes[8..]).unwrap();
        assert_eq!(back, payload);
    }

    #[test]
    fn clear_command_sends_a_null_activity() {
        let cmd = set_activity(7, None, 3);
        assert_eq!(cmd["cmd"], "SET_ACTIVITY");
        assert_eq!(cmd["args"]["pid"], 7);
        assert!(cmd["args"]["activity"].is_null());
        assert_eq!(cmd["nonce"], "3");
    }

    #[cfg(unix)]
    #[test]
    fn socket_paths_cover_runtime_dir_flatpak_and_tmp() {
        let paths = socket_paths(|k| (k == "XDG_RUNTIME_DIR").then(|| "/run/user/1000".into()));
        let has = |p: &str| paths.iter().any(|x| x == std::path::Path::new(p));
        assert!(has("/run/user/1000/discord-ipc-0"));
        assert!(has(
            "/run/user/1000/app/com.discordapp.Discord/discord-ipc-0"
        ));
        assert!(has("/tmp/discord-ipc-9"));
        assert_eq!(
            paths[0],
            std::path::Path::new("/run/user/1000/discord-ipc-0")
        );
    }

    /// End to end against a fake Discord: handshake, then one card.
    #[cfg(unix)]
    #[test]
    fn ipc_handshakes_and_sets_activity_against_a_fake_server() {
        use std::io::{Read, Write};
        use std::os::unix::net::UnixListener;
        let dir = std::env::temp_dir().join(format!("yutu-discord-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let sock = dir.join("discord-ipc-0");
        let _ = std::fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock).unwrap();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut frames = Vec::new();
            for reply in ["READY", "SET_ACTIVITY"] {
                let mut h = [0u8; 8];
                s.read_exact(&mut h).unwrap();
                let (op, len) = decode_header(h);
                let mut body = vec![0u8; len as usize];
                s.read_exact(&mut body).unwrap();
                frames.push((op, serde_json::from_slice::<Value>(&body).unwrap()));
                let answer = if reply == "READY" {
                    json!({ "cmd": "DISPATCH", "evt": "READY" })
                } else {
                    json!({ "cmd": "SET_ACTIVITY", "evt": null })
                };
                s.write_all(&encode_frame(OP_FRAME, &answer)).unwrap();
            }
            frames
        });
        let stream = std::os::unix::net::UnixStream::connect(&sock).unwrap();
        let mut ipc = Ipc { stream, nonce: 0 };
        ipc.write(OP_HANDSHAKE, &json!({ "v": 1, "client_id": "42" }))
            .unwrap();
        assert_eq!(ipc.read().unwrap().1["evt"], "READY");
        ipc.set(Some(card(5).activity())).unwrap();
        let frames = server.join().unwrap();
        assert_eq!(frames[0].1["client_id"], "42");
        assert_eq!(frames[1].0, OP_FRAME);
        assert_eq!(frames[1].1["args"]["activity"]["details"], "Song");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
