//! Local control protocol: lets scripts and AI agents drive the running
//! app with semantic commands (play, search, navigate, screenshot)
//! instead of synthesizing mouse input.
//!
//! Rules:
//! - Opt-in: the app only listens when started with `--control` or
//!   `YUTU_CONTROL=1`. Nothing listens by default.
//! - Transport: a Unix domain socket in a per-user `0700` directory,
//!   the socket itself `0600`. Local same-user access only, no TCP.
//! - Wire format: one JSON object per line each way. The request is
//!   `{"args":["play","<id>"]}` (the same words the `ctl` CLI takes),
//!   the reply `{"ok":true,"data":...}` or `{"ok":false,"error":"..."}`.
//!   Any client works (`socat`, Python), the CLI is just a thin one.
//! - Parsing lives here (pure, tested); the UI only executes a typed
//!   [`Command`].

use std::path::PathBuf;

/// One typed control command, parsed from CLI-style words.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Liveness probe (replies with the app version).
    Ping,
    /// Full UI/playback snapshot (route, now playing, window, flags).
    State,
    /// Manual queue + autoplay tail.
    Queue,
    /// Current search results (tracks, albums, artists, playlists).
    Results,
    /// The user's playlists (id, title, track count).
    Playlists,
    /// Tracks on the open page (playlist, album, artist, history).
    Page,
    /// Run a search and show the search page.
    Search(String),
    /// Pick a search filter chip (one of [`SEARCH_FILTERS`]).
    SearchFilter(String),
    /// Play a track by id (replaces the queue, like a row click).
    Play(String),
    /// Play the nth track (0-based) of the current search results.
    PlayResult(usize),
    /// Play a playlist from its first track.
    PlayPlaylist(String),
    /// Add every song of a playlist (own or public) to the queue;
    /// `true` inserts them right after the song playing.
    QueuePlaylist(String, bool),
    /// Start a radio mix seeded by a track id.
    Radio(String),
    Pause,
    Resume,
    Toggle,
    Stop,
    Next,
    Prev,
    /// Seek to an absolute position in seconds.
    Seek(f64),
    /// Volume 0.0..=1.0.
    Volume(f32),
    Mute,
    /// Volume leveling between songs; `None` toggles.
    Level(Option<bool>),
    /// Logarithmic volume slider; `None` toggles.
    LogVolume(Option<bool>),
    /// Karaoke (vocals lowered); `None` toggles.
    Karaoke(Option<bool>),
    /// Karaoke vocals level 0.0..=1.0 (1 = as mixed).
    KaraokeVocals(f32),
    /// Karaoke's model on the CPU (`false`: the GPU first); `None`
    /// toggles.
    KaraokeCpu(Option<bool>),
    /// Karaoke lowers only the lead vocal (`false`: all vocals); `None`
    /// toggles.
    KaraokeLead(Option<bool>),
    /// `None` toggles.
    Shuffle(Option<bool>),
    /// `None` cycles.
    Repeat(Option<RepeatArg>),
    /// Append a track id to the manual queue.
    Enqueue(String),
    /// Insert a track id right after the current one.
    PlayNext(String),
    /// Jump to a manual-queue index (0-based).
    Jump(usize),
    /// Remove a track id from the queue.
    Remove(String),
    /// Move a queued track id (not the one playing) to the top of the
    /// autoplay list.
    ToAutoplay(String),
    ClearQueue,
    /// Save the queue and autoplay songs as a playlist: with a title
    /// it is created right away, without one the dialog opens.
    SaveQueue(Option<String>),
    /// Toggle like on a track id (the current track when omitted).
    Like(Option<String>),
    /// Copy a track's YouTube Music link to the clipboard (the current
    /// track when omitted), like the context menu's "Copy link".
    Link(Option<String>),
    /// Search history: `None` shows the recent searches under the empty
    /// search box, `Some(query)` removes that search from the account's
    /// history (signed in, with the row shown).
    SearchHistory(Option<String>),
    /// Subscribe to an artist channel (`None` toggles); signed in, with
    /// the artist page loaded.
    Subscribe(String, Option<bool>),
    /// Hide an artist from recommendations (`None` toggles); signed in,
    /// with the artist page loaded.
    HideArtist(String, Option<bool>),
    /// Go to a page: `home`, `explore`, `search`, `history`, `library`,
    /// `discovery`, `explore:<browse-id>[:<params>]`,
    /// `back`, `forward` (`settings` opens the dialog), `artist:<id>`, `album:<id>`,
    /// `playlist:<id>`, `lyrics:<id>`, `artist-more:<channel>:<shelf>`,
    /// `artist-songs:<id>`.
    Nav(String),
    /// Now Playing drawer.
    NowPlaying(Option<bool>),
    /// Now Playing fullscreen (opens the drawer when turned on).
    Fullscreen(Option<bool>),
    /// Library drawer/rail (Narrow: drawer, else pin).
    Library(Option<bool>),
    /// Queue drawer/rail (Narrow: drawer, else pin).
    QueuePanel(Option<bool>),
    /// Close menus, dialogs and drawers (like Esc).
    Escape,
    /// Resize the window (logical pixels).
    Resize(f32, f32),
    /// Capture the real window to a PNG at this path.
    Screenshot(Option<PathBuf>),
    /// Hyprland: float (`Some(true)`), tile (`Some(false)`) or toggle
    /// the window, like a Super+T keybind.
    Float(Option<bool>),
    /// Mini player window (picture-in-picture).
    Mini(MiniArg),
    /// Now Playing's song / music video switch and the video windows.
    Video(VideoArg),
    /// Show the main window (reopened when the mini player closed it).
    Show,
    /// Romaji under Japanese lyrics (`None` toggles).
    LyricsRomaji(Option<bool>),
    /// `lyrics translate [on|off]`: a translation under each line
    /// (`None` toggles).
    LyricsTranslate(Option<bool>),
    /// `lyrics translate-lang <code|default>`: translation language for
    /// this run (`None` = back to the Settings default).
    LyricsTranslateLang(Option<String>),
    /// Upload a device-only playlist to YouTube Music, or stop syncing
    /// a YouTube Music one (it stays as a device-only copy).
    PlaylistSync(String, PlaylistSyncArg),
    /// Lyrics view: back to autoscroll after a manual scroll.
    LyricsFollow,
    /// Lyrics text size step: `1` bigger, `-1` smaller, `0` back to
    /// the default size.
    LyricsSize(i8),
    /// Now Playing tab: `up-next`, `lyrics`, `comments` or `related`.
    NpTab(String),
    /// Page a shelf's strip like its arrow buttons: forward or back,
    /// and which shelf on screen (0-based).
    Strip(bool, usize),
    /// Report plays to YouTube Music (`None` toggles).
    ReportPlays(Option<bool>),
    /// Queue sync with the account (`None` = toggle).
    SyncQueue(Option<bool>),
    /// Answer "Continue from your other device?".
    QueueOffer(bool),
    /// Hide explicit songs (`None` toggles).
    HideExplicit(Option<bool>),
    /// Save on this device: a song id (the current track when omitted),
    /// `playlist:<id>` or `album:<id>`.
    Download(Option<String>),
    /// Remove a download (same targets).
    RemoveDownload(String),
    /// The Downloads playlist (`None` toggles).
    DownloadsPlaylist(Option<bool>),
    /// Save music videos too (`None` toggles).
    DownloadVideos(Option<bool>),
    /// Quality music videos are saved at (stream height).
    DownloadQuality(u32),
    /// The downloads folder: a full path, `default`, or shown (`None`).
    DownloadFolder(Option<String>),
    /// Remove every download, or only the videos.
    ClearDownloads {
        videos: bool,
    },
    /// Scrobbling switch (`None` toggles).
    Scrobble(Option<bool>),
    /// Discord Rich Presence (`None` toggles).
    Discord(Option<bool>),
    /// Autoplay: related songs after the queue (`None` toggles).
    Autoplay(Option<bool>),
    /// Themes: list, pick, reload, art accent.
    Theme(ThemeArg),
    /// YouTube Music home feed: reload, pick a mood chip.
    Home(HomeArg),
    /// EQ preamp in dB (-12 to 12).
    EqPreamp(f32),
    /// Cast to a network speaker.
    Cast(CastArg),
    /// Recognize song (listen and name what plays).
    Recognize(RecognizeArg),
    /// Info dialog (song credits, album notes, artist About).
    Info(InfoArg),
    /// Settings dialog: open (on a section), search, close.
    Settings(SettingsArg),
    /// Keyboard shortcuts: list, rebind, reset, run, record.
    Keys(KeysArg),
    /// The header's account menu (`None` toggles).
    AccountMenu(Option<bool>),
    /// Add to playlist dialog (search, add, remove).
    SaveTo(SaveToArg),
    /// Open the "Sign in with Google" window. Over a local library
    /// the app asks what to keep first; the arg answers that ahead.
    SignIn(Option<SignInLibrary>),
    /// Save the session and close the app.
    Quit,
}

/// `keys` subcommands (action and chord words are checked by the UI,
/// which owns the keymap).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeysArg {
    /// Every action with its chords and defaults (bare `keys`).
    List,
    /// Replace an action's chords (empty unbinds it).
    Set(String, Vec<String>),
    /// Back to the defaults: one action, or all of them.
    Reset(Option<String>),
    /// Run an action as if its key were pressed.
    Press(String),
    /// Open Settings on the shortcuts and listen for a slot's keys
    /// (0 or 1), like a click on its box.
    Record(String, usize),
    /// Show the shortcut hints, like holding Alt (`None` toggles).
    Hints(Option<bool>),
}

/// `mini` subcommands.
#[derive(Debug, Clone, PartialEq)]
pub enum MiniArg {
    /// Open when closed, close when open (bare `mini`).
    Toggle,
    Open,
    Close,
    /// Close it and bring the main window forward.
    Restore,
    /// Lyrics ticker; `None` toggles.
    Lyrics(Option<bool>),
    /// Capture the mini window to a PNG.
    Screenshot(Option<PathBuf>),
}

/// `video` subcommands.
#[derive(Debug, Clone, PartialEq)]
pub enum VideoArg {
    /// Show the music video (`Some(true)`), the song (`Some(false)`) or
    /// switch (bare `video`).
    Show(Option<bool>),
    /// Video full screen; `None` toggles.
    Fullscreen(Option<bool>),
    /// Video picture-in-picture window; `None` toggles.
    Pip(Option<bool>),
    /// Video quality (stream height: 1080, 720, 480 or 360).
    Quality(u32),
}

/// `home` subcommands.
#[derive(Debug, Clone, PartialEq)]
pub enum HomeArg {
    /// Fetch the feed again now.
    Reload,
    /// Pick a mood chip by its title (any case), `None` = the plain feed.
    Chip(Option<String>),
}

/// `settings` subcommands.
#[derive(Debug, Clone, PartialEq)]
pub enum SettingsArg {
    /// Open the dialog, on a section by name when given (`account`,
    /// `playback`, `lyrics`, `appearance`, `shortcuts`, `language`,
    /// `connections`, `about`).
    Open(Option<String>),
    /// Open the dialog and search its settings for this text.
    Search(String),
    Close,
}

/// `playlist-sync` actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaylistSyncArg {
    Upload,
    Stop,
}

/// `sign-in` library choice (local library before the account's).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInLibrary {
    /// Keep the playlists on this device.
    Keep,
    /// Start fresh from the account.
    Fresh,
}

/// `theme` subcommands.
#[derive(Debug, Clone, PartialEq)]
pub enum ThemeArg {
    /// Every theme (id, name, base, active) plus the picks (bare `theme`).
    List,
    /// Pick a theme id, or `system` to follow the OS light/dark mode.
    Set(String),
    /// Re-read the user themes folder.
    Reload,
    /// Import a theme file (`.toml`, `.json`, `.wsz`, `.css`, `.rics`).
    Import(String),
    /// Better Lyrics themes: the list, or import one by id.
    Store(Option<String>),
    /// Winamp Skin Museum: list or search.
    Skins(String),
    /// Import a museum skin by id.
    Skin(String),
    /// Accent from album art; `None` toggles.
    AccentFromArt(Option<bool>),
    /// Classic (Winamp skin) mini player scale (1 to 4).
    SkinSize(f32),
    /// Windows 11 backdrop behind the main window.
    Backdrop(crate::backdrop::WindowBackdrop),
}

/// `cast` subcommands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CastArg {
    /// Session + devices from the last scan (bare `cast`).
    Show,
    /// Scan the network again.
    Scan,
    /// Connect to a device by name, id, or index in the last scan.
    To(String),
    /// Back to this computer.
    Off,
}

/// `info` subcommands: which dialog to open (ids as `ctl results`,
/// `queue` and `state` print them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InfoArg {
    /// The song playing (or this id).
    Song(Option<String>),
    /// An album id or route.
    Album(String),
    /// An artist channel id or name.
    Artist(String),
    /// The open dialog's state (target, loaded details).
    Show,
    Close,
}

/// `save-to` subcommands: open the Add to playlist dialog, or press a
/// row of the open one (playlist id or title).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveToArg {
    /// The song playing (or this id).
    Song(Option<String>),
    /// An album id or route.
    Album(String),
    /// A playlist id (own or public).
    Playlist(String),
    /// Filter the open dialog's playlists.
    Filter(String),
    Add(String),
    Remove(String),
    /// Create a playlist holding the dialog's target.
    New(String),
    /// The open dialog's state (target, filter, playlists).
    Show,
    Close,
}

/// `recognize` subcommands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecognizeArg {
    /// Open the dialog and listen; `Some` picks the source first
    /// (`system` / `mic`, as the app's `CaptureSource` names them).
    Listen(Option<&'static str>),
    /// Stop listening (the dialog stays).
    Stop,
    /// The dialog's state and the last result.
    Show,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatArg {
    Off,
    All,
    One,
}

/// Command list for `ctl help` (one line per command).
/// Search filter chip names `search-filter` takes (the UI's own
/// `ctl` spellings, also reported by `state`).
pub const SEARCH_FILTERS: [&str; 7] = [
    "all",
    "songs",
    "videos",
    "albums",
    "artists",
    "playlists",
    "featured",
];

pub const HELP: &str = "\
yutu-mux ctl <command> [args]   (start the app with --control or YUTU_CONTROL=1)

Inspect:
  ping                     check the app is listening
  state                    route, now playing, position, window, flags
  queue                    manual queue + autoplay tail
  results                  current search results
  playlists                your playlists
  page                     tracks on the open page

Playback:
  search <query...>        search and open the results page
  search-filter <name>     all|songs|videos|albums|artists|playlists|featured
  play <track-id>          play a track (replaces the queue)
  play-result <n>          play the nth search result (0-based)
  play-playlist <id>       play a playlist
  queue-playlist <id> [next]  queue a playlist (next: after the song playing)
  radio <track-id>         start a radio mix
  pause | resume | toggle | stop | next | prev
  seek <seconds>           absolute position
  volume <0..1>            set volume (unmutes)
  mute                     toggle mute
  level [on|off]           volume leveling between songs (toggle or set)
  log-volume [on|off]      logarithmic volume slider (toggle or set)
  karaoke [on|off]         lower the vocals (toggle or set)
  karaoke vocals <0..1>    karaoke vocals level (0 = lowest, 1 = as mixed)
  karaoke cpu [on|off]     run karaoke on the CPU (off: the GPU first)
  karaoke lead [on|off]    lower only the lead vocal (off: all vocals)
  shuffle [on|off]         toggle or set
  autoplay [on|off]        related songs after the queue (toggle or set)
  repeat [off|all|one]     cycle or set
  enqueue <track-id>       append to the queue
  play-next <track-id>     insert after the current track
  jump <index>             jump to a queue index (0-based)
  remove <track-id>        remove from the queue
  to-autoplay <track-id>   move a queued song to the top of autoplay
  clear-queue              clear the manual queue
  save-queue [title]       save the queue as a playlist (no title: dialog)
  like [track-id]          toggle like (current track by default)
  playlist-sync <id> upload|stop     upload a device-only playlist, or
                                     stop syncing one (keeps a local copy)
  sign-in [keep|fresh]     open the Sign in with Google window (over a
                           local library: keep its playlists or start fresh)
  link [track-id]          copy the song link (current track by default)
  search-history           show recent searches (signed in)
  search-history remove <query...>   remove a search from your history
  subscribe <channel> [on|off]       subscribe to an artist (toggle or set)
  hide-artist <channel> [on|off]     hide an artist from recommendations

UI:
  nav <page>               home|explore|search|history|discovery
                           back|forward|reload
                           explore:FEmusic_new_releases|explore:FEmusic_charts
                           explore:FEmusic_moods_and_genres
                           artist:<id>|album:<id>|playlist:<id>|lyrics:<id>
                           artist-more:<channel>:<shelf> (a shelf's More)
                           artist-songs:<id> (all top songs)
  now-playing [on|off]     Now Playing drawer
  fullscreen [on|off]      Now Playing fullscreen
  library [on|off]         library panel
  queue-panel [on|off]     queue panel
  escape                   close menus, dialogs and drawers
  settings [section|close] settings dialog (account|playback|lyrics|
                           appearance|shortcuts|language|connections|
                           about)
  settings search <text>   open settings filtered by a search
  keys                     keyboard shortcuts (actions, keys, defaults)
  keys set <action> <keys...|none>  rebind an action (ctrl+shift+k)
  keys reset [action]      default keys for one action, or all
  keys press <action>      run an action like its key
  keys record <action> [0|1]  listen for a slot's keys in Settings
  keys hints [on|off]      shortcut keys on the controls (like holding Alt)
  account-menu [on|off]    the header's account menu (toggle or set)
  resize <w> <h>           resize the window (logical px; Hyprland: float first)
  float [on|off]           Hyprland: float, tile or toggle the window
  screenshot [path.png]    capture the window (default: temp dir)
  show                     show the main window (the mini player closes it)
  mini [open|close|restore]          mini player (bare: toggle)
  mini lyrics [on|off]               mini player lyrics ticker
  mini screenshot [path.png]         capture the mini player window
  video [song|video]                 Now Playing: song or music video
  video fullscreen [on|off]          music video full screen
  video pip [on|off]                 music video picture in picture
  video quality <1080|720|480|360>   music video quality
  lyrics romaji [on|off]             romaji under Japanese lyrics
  lyrics translate [on|off]          translation under each lyric line
  lyrics translate-lang <code|default>  translation language (en, es, ja...)
  lyrics follow                      back to autoscroll after a manual scroll
  lyrics size <bigger|smaller|reset> lyrics text size
  np-tab <up-next|lyrics|comments|related>  Now Playing tab
  strip <next|prev> [n]              scroll shelf n (from 0) on screen by a page
  report-plays [on|off]              add plays to the YouTube Music history
  sync-queue [on|off]                keep the queue in sync with YouTube Music
  sync-queue <continue|dismiss>      answer the other device's queue dialog
  home reload                        fetch the YouTube Music home again
  home chip <name|off>               pick a home mood chip (off: plain feed)
  hide-explicit [on|off]             hide songs marked explicit (E)
  download [id]                      save a song on this device (default: the
                                     song playing), playlist:<id> or album:<id>
  download remove <id>               remove a download (same ids)
  download playlist [on|off]         show the Downloads playlist
  download videos [on|off]           save music videos too
  download quality <1080|720|480|360>  quality videos are saved at
  download folder [path|default]     change the downloads folder (bare: open it)
  download clear <all|videos>        remove every download, or all videos
  scrobble [on|off]                  scrobble to ListenBrainz
  discord [on|off]                   show the song on your Discord profile
  theme [list]                       themes and the current pick
  theme set <id|system>              pick a theme (system: follow the OS)
  theme reload                       re-read the user themes folder
  theme import <path>                import a theme file (.toml .json .wsz .css .rics)
  theme store [id]                   Better Lyrics themes: list them, or import one
  theme skins [words]                Winamp Skin Museum: list or search skins
  theme skin <id>                    import one of them
  theme art [on|off]                 accent color from album art
  theme size <1..4>                  Winamp skin mini player scale
  theme backdrop <name>              Windows 11 backdrop (off|mica|mica-alt|acrylic)
  eq preamp <-12..12>                EQ preamp in dB
  cast                     cast session + speakers from the last scan
  cast scan                look for speakers on the network
  cast <name|index>        play on a speaker from the last scan
  cast off                 back to this computer
  recognize [system|mic]   listen, then search for the song playing (Shazam)
  recognize stop|show      stop listening, dialog state + last song heard
  info [song [id]]         song info + credits (default: the song playing)
  info album|artist <id>   album or artist info
  info show|close          the open info dialog, or close it
  save-to [song [id]]      Add to playlist dialog (default: the song playing)
  save-to album <id>       Add to playlist dialog for an album
  save-to playlist <id>    Add to playlist dialog for a playlist's songs
  save-to filter [text]    search the open dialog's playlists
  save-to add|remove <playlist>      press a row (playlist id or title)
  save-to new <title>      new playlist holding the dialog's song or album
  save-to show|close       the open dialog's playlists, or close it
  quit                     save the session and close the app

Client flags:
  --wait                   after the command, poll until the app is idle
  --timeout <secs>         wait limit (default 20)
  --socket <path>          socket path (default: per-user runtime dir)";

fn need<'a>(args: &'a [String], i: usize, what: &str) -> Result<&'a str, String> {
    args.get(i)
        .map(String::as_str)
        .ok_or_else(|| format!("missing {what}"))
}

fn on_off(arg: Option<&String>) -> Result<Option<bool>, String> {
    match arg.map(|s| s.to_ascii_lowercase()).as_deref() {
        None => Ok(None),
        Some("on" | "true" | "1" | "open") => Ok(Some(true)),
        Some("off" | "false" | "0" | "close") => Ok(Some(false)),
        Some("toggle") => Ok(None),
        Some(other) => Err(format!("expected on|off, got `{other}`")),
    }
}

/// `1080`, `1080p`...: one of the video qualities.
fn video_height(arg: Option<&String>) -> Result<u32, String> {
    arg.map(|s| s.to_ascii_lowercase())
        .and_then(|s| s.trim_end_matches('p').parse().ok())
        .filter(|h| crate::ytdlp::VIDEO_HEIGHTS.contains(h))
        .ok_or_else(|| "video quality needs 1080, 720, 480 or 360".to_string())
}

fn num<T: std::str::FromStr>(s: &str, what: &str) -> Result<T, String> {
    s.parse().map_err(|_| format!("invalid {what}: `{s}`"))
}

/// Parse CLI-style words (`["seek", "42"]`) into a [`Command`].
pub fn parse_command(args: &[String]) -> Result<Command, String> {
    let Some(cmd) = args.first() else {
        return Err("empty command (try `help`)".into());
    };
    let rest = || args[1..].join(" ");
    let c = match cmd.as_str() {
        "ping" => Command::Ping,
        "state" | "status" => Command::State,
        "queue" => Command::Queue,
        "results" => Command::Results,
        "playlists" => Command::Playlists,
        "page" => Command::Page,
        "search" => {
            let q = rest();
            if q.trim().is_empty() {
                return Err("missing search query".into());
            }
            Command::Search(q)
        }
        "search-filter" => {
            let name = need(args, 1, "filter name")?.to_ascii_lowercase();
            if !SEARCH_FILTERS.contains(&name.as_str()) {
                return Err(format!(
                    "unknown search filter `{name}` ({})",
                    SEARCH_FILTERS.join("|")
                ));
            }
            Command::SearchFilter(name)
        }
        "play" => Command::Play(need(args, 1, "track id")?.into()),
        "play-result" => Command::PlayResult(num(need(args, 1, "result index")?, "index")?),
        "play-playlist" => Command::PlayPlaylist(need(args, 1, "playlist id")?.into()),
        "queue-playlist" => Command::QueuePlaylist(
            need(args, 1, "playlist id")?.into(),
            match args.get(2).map(|s| s.to_ascii_lowercase()).as_deref() {
                None => false,
                Some("next") => true,
                Some(other) => return Err(format!("unknown queue-playlist option `{other}` (next)")),
            },
        ),
        "radio" => Command::Radio(need(args, 1, "track id")?.into()),
        "pause" => Command::Pause,
        "resume" => Command::Resume,
        "toggle" => Command::Toggle,
        "stop" => Command::Stop,
        "next" => Command::Next,
        "prev" | "previous" => Command::Prev,
        "seek" => {
            let s: f64 = num(need(args, 1, "seconds")?, "seconds")?;
            if !s.is_finite() || s < 0.0 {
                return Err("seconds must be >= 0".into());
            }
            Command::Seek(s)
        }
        "volume" => {
            let v: f32 = num(need(args, 1, "volume")?, "volume")?;
            if !(0.0..=1.0).contains(&v) {
                return Err("volume must be within 0..1".into());
            }
            Command::Volume(v)
        }
        "mute" => Command::Mute,
        "level" => Command::Level(on_off(args.get(1))?),
        "log-volume" => Command::LogVolume(on_off(args.get(1))?),
        "karaoke" => match args.get(1).map(String::as_str) {
            Some("vocals") => {
                let v: f32 = num(need(args, 2, "vocals level")?, "vocals level")?;
                if !(0.0..=1.0).contains(&v) {
                    return Err("vocals level must be within 0..1".into());
                }
                Command::KaraokeVocals(v)
            }
            Some("cpu") => Command::KaraokeCpu(on_off(args.get(2))?),
            Some("lead") => Command::KaraokeLead(on_off(args.get(2))?),
            _ => Command::Karaoke(on_off(args.get(1))?),
        },
        "shuffle" => Command::Shuffle(on_off(args.get(1))?),
        "repeat" => Command::Repeat(match args.get(1).map(String::as_str) {
            None => None,
            Some("off" | "none") => Some(RepeatArg::Off),
            Some("all" | "playlist") => Some(RepeatArg::All),
            Some("one" | "track") => Some(RepeatArg::One),
            Some(o) => return Err(format!("expected off|all|one, got `{o}`")),
        }),
        "enqueue" => Command::Enqueue(need(args, 1, "track id")?.into()),
        "play-next" => Command::PlayNext(need(args, 1, "track id")?.into()),
        "jump" => Command::Jump(num(need(args, 1, "queue index")?, "index")?),
        "remove" => Command::Remove(need(args, 1, "track id")?.into()),
        "to-autoplay" => Command::ToAutoplay(need(args, 1, "track id")?.into()),
        "clear-queue" => Command::ClearQueue,
        "save-queue" => {
            let t = rest();
            let t = t.trim();
            Command::SaveQueue((!t.is_empty()).then(|| t.to_string()))
        }
        "like" => Command::Like(args.get(1).cloned()),
        "link" | "copy-link" => Command::Link(args.get(1).cloned()),
        "search-history" => match args.get(1).map(String::as_str) {
            None => Command::SearchHistory(None),
            Some("remove") => {
                let q = args[2..].join(" ");
                if q.trim().is_empty() {
                    return Err("missing search to remove".into());
                }
                Command::SearchHistory(Some(q))
            }
            Some(other) => return Err(format!("expected `remove`, got `{other}`")),
        },
        "subscribe" => Command::Subscribe(
            need(args, 1, "artist channel id")?.into(),
            on_off(args.get(2))?,
        ),
        "hide-artist" => Command::HideArtist(
            need(args, 1, "artist channel id")?.into(),
            on_off(args.get(2))?,
        ),
        "nav" | "go" => Command::Nav(need(args, 1, "page")?.into()),
        "now-playing" => Command::NowPlaying(on_off(args.get(1))?),
        "fullscreen" => Command::Fullscreen(on_off(args.get(1))?),
        "library" => Command::Library(on_off(args.get(1))?),
        "queue-panel" => Command::QueuePanel(on_off(args.get(1))?),
        "escape" | "esc" => Command::Escape,
        "resize" => {
            let w: f32 = num(need(args, 1, "width")?, "width")?;
            let h: f32 = num(need(args, 2, "height")?, "height")?;
            if !(w.is_finite() && h.is_finite()) || w <= 0.0 || h <= 0.0 {
                return Err("width and height must be > 0".into());
            }
            Command::Resize(w, h)
        }
        "screenshot" => Command::Screenshot(args.get(1).map(PathBuf::from)),
        "float" => Command::Float(on_off(args.get(1))?),
        "tile" => Command::Float(Some(false)),
        "mini" => Command::Mini(
            match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                None | Some("toggle") => MiniArg::Toggle,
                Some("open" | "on") => MiniArg::Open,
                Some("close" | "off") => MiniArg::Close,
                Some("restore") => MiniArg::Restore,
                Some("lyrics") => MiniArg::Lyrics(on_off(args.get(2))?),
                Some("screenshot") => MiniArg::Screenshot(args.get(2).map(PathBuf::from)),
                Some(other) => {
                    return Err(format!(
                        "unknown mini action `{other}` (open|close|restore|lyrics|screenshot)"
                    ))
                }
            },
        ),
        "video" => Command::Video(
            match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                None | Some("toggle") => VideoArg::Show(None),
                Some("video" | "on") => VideoArg::Show(Some(true)),
                Some("song" | "off") => VideoArg::Show(Some(false)),
                Some("fullscreen" | "full") => VideoArg::Fullscreen(on_off(args.get(2))?),
                Some("pip") => VideoArg::Pip(on_off(args.get(2))?),
                Some("quality") => {
                    VideoArg::Quality(video_height(args.get(2))?)
                }
                Some(other) => {
                    return Err(format!(
                        "unknown video action `{other}` (song|video|fullscreen|pip|quality)"
                    ))
                }
            },
        ),
        "lyrics" => match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("romaji") => Command::LyricsRomaji(on_off(args.get(2))?),
            Some("translate") => Command::LyricsTranslate(on_off(args.get(2))?),
            Some("translate-lang") => {
                let code = need(args, 2, "language code")?;
                if code.eq_ignore_ascii_case("default") {
                    Command::LyricsTranslateLang(None)
                } else {
                    match crate::lyrics_translate::known_language(code) {
                        Some(c) => Command::LyricsTranslateLang(Some(c.to_string())),
                        None => return Err(format!("unknown translation language `{code}`")),
                    }
                }
            }
            Some("follow") => Command::LyricsFollow,
            Some("size") => match args.get(2).map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("bigger" | "+" | "up") => Command::LyricsSize(1),
                Some("smaller" | "-" | "down") => Command::LyricsSize(-1),
                Some("reset" | "default") => Command::LyricsSize(0),
                _ => return Err("lyrics size wants bigger|smaller|reset".into()),
            },
            Some(other) => {
                return Err(format!(
                    "unknown lyrics action `{other}` (romaji|translate|translate-lang|follow|size)"
                ))
            }
            None => {
                return Err(
                    "missing lyrics action (romaji|translate|translate-lang|follow|size)"
                        .into(),
                )
            }
        },
        "np-tab" => {
            let tab = need(args, 1, "tab")?.to_ascii_lowercase();
            if !matches!(tab.as_str(), "up-next" | "lyrics" | "comments" | "related") {
                return Err(format!(
                    "unknown tab `{tab}` (up-next|lyrics|comments|related)"
                ));
            }
            Command::NpTab(tab)
        }
        "strip" => {
            let next = match need(args, 1, "direction (next|prev)")? {
                "next" => true,
                "prev" => false,
                other => return Err(format!("unknown direction `{other}` (next|prev)")),
            };
            let index = match args.get(2) {
                Some(n) => n.parse().map_err(|_| format!("bad shelf number `{n}`"))?,
                None => 0,
            };
            Command::Strip(next, index)
        }
        "playlist-sync" => {
            let id = need(args, 1, "playlist id")?.to_string();
            let action = match need(args, 2, "action (upload|stop)")?
                .to_ascii_lowercase()
                .as_str()
            {
                "upload" => PlaylistSyncArg::Upload,
                "stop" | "unsync" => PlaylistSyncArg::Stop,
                other => {
                    return Err(format!(
                        "unknown playlist-sync action `{other}` (upload|stop)"
                    ))
                }
            };
            Command::PlaylistSync(id, action)
        }
        "report-plays" => Command::ReportPlays(on_off(args.get(1))?),
        "sync-queue" => match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("continue") => Command::QueueOffer(true),
            Some("dismiss") => Command::QueueOffer(false),
            _ => Command::SyncQueue(on_off(args.get(1))?),
        },
        "home" => Command::Home(
            match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                Some("reload") => HomeArg::Reload,
                Some("chip") => {
                    let name = args[2..].join(" ");
                    let name = name.trim();
                    if name.is_empty() {
                        return Err("missing chip name (or `off`)".into());
                    }
                    HomeArg::Chip((!name.eq_ignore_ascii_case("off")).then(|| name.to_string()))
                }
                Some(other) => return Err(format!("unknown home action `{other}` (reload|chip)")),
                None => return Err("missing home action (reload|chip)".into()),
            },
        ),
        "hide-explicit" => Command::HideExplicit(on_off(args.get(1))?),
        "download" => match args.get(1).map(String::as_str) {
            Some("remove") => Command::RemoveDownload(need(args, 2, "id")?.to_string()),
            Some("playlist") => Command::DownloadsPlaylist(on_off(args.get(2))?),
            Some("videos") => Command::DownloadVideos(on_off(args.get(2))?),
            Some("quality") => Command::DownloadQuality(video_height(args.get(2))?),
            Some("folder") => {
                Command::DownloadFolder((args.len() > 2).then(|| args[2..].join(" ")))
            }
            Some("clear") => match need(args, 2, "all|videos")? {
                "all" => Command::ClearDownloads { videos: false },
                "videos" => Command::ClearDownloads { videos: true },
                other => return Err(format!("cannot clear `{other}` (all|videos)")),
            },
            id => Command::Download(id.map(str::to_string)),
        },
        "scrobble" => Command::Scrobble(on_off(args.get(1))?),
        "discord" => Command::Discord(on_off(args.get(1))?),
        "settings" => Command::Settings(
            match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                None | Some("open") => SettingsArg::Open(None),
                Some("close") => SettingsArg::Close,
                Some("search") => SettingsArg::Search(args[2..].join(" ")),
                Some(section) => SettingsArg::Open(Some(section.to_string())),
            },
        ),
        "keys" | "shortcuts" => Command::Keys(
            match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                None | Some("list") => KeysArg::List,
                Some("set") => {
                    let action = need(args, 2, "action (see `keys`)")?.to_string();
                    let keys: Vec<String> = args.iter().skip(3).cloned().collect();
                    if keys.is_empty() {
                        return Err("missing keys (or `none`)".into());
                    }
                    let none = keys.len() == 1 && keys[0].eq_ignore_ascii_case("none");
                    KeysArg::Set(action, if none { vec![] } else { keys })
                }
                Some("reset") => KeysArg::Reset(args.get(2).cloned()),
                Some("hints") => KeysArg::Hints(on_off(args.get(2))?),
                Some("press" | "run") => {
                    KeysArg::Press(need(args, 2, "action (see `keys`)")?.to_string())
                }
                Some("record") => KeysArg::Record(
                    need(args, 2, "action (see `keys`)")?.to_string(),
                    match args.get(3) {
                        None => 0,
                        Some(n) => num(n, "slot")?,
                    },
                ),
                Some(other) => {
                    return Err(format!(
                        "unknown keys action `{other}` (list|set|reset|press|record|hints)"
                    ))
                }
            },
        ),
        "account-menu" => Command::AccountMenu(on_off(args.get(1))?),
        "autoplay" => Command::Autoplay(on_off(args.get(1))?),
        "theme" => Command::Theme(
            match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                None | Some("list") => ThemeArg::List,
                Some("set") => ThemeArg::Set(
                    args.get(2)
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .ok_or("missing theme id (see `theme list`)")?,
                ),
                Some("reload") => ThemeArg::Reload,
                Some("import") => ThemeArg::Import(
                    Some(args[2..].join(" ").trim().to_string())
                        .filter(|s| !s.is_empty())
                        .ok_or("missing theme file path")?,
                ),
                Some("store") => ThemeArg::Store(
                    args.get(2)
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty()),
                ),
                Some("skins") => ThemeArg::Skins(args[2..].join(" ").trim().to_string()),
                Some("skin") => ThemeArg::Skin(
                    args.get(2)
                        .map(|s| s.trim().to_lowercase())
                        .filter(|s| crate::skin_museum::valid_md5(s))
                        .ok_or("missing skin id (see `theme skins`)")?,
                ),
                Some("art") => ThemeArg::AccentFromArt(on_off(args.get(2))?),
                Some("size") => ThemeArg::SkinSize(
                    args.get(2)
                        .map(|s| s.trim_end_matches(['x', 'X']))
                        .and_then(|s| s.parse::<f32>().ok())
                        .filter(|v| (1.0..=4.0).contains(v))
                        .ok_or("size must be between 1 and 4")?,
                ),
                Some("backdrop") => ThemeArg::Backdrop(
                    args.get(2)
                        .and_then(|s| crate::backdrop::WindowBackdrop::parse(s))
                        .ok_or("backdrop must be off, mica, mica-alt or acrylic")?,
                ),
                Some(other) => {
                    return Err(format!(
                        "unknown theme action `{other}` (list|set|reload|import|store|skins|skin|art|size|backdrop)"
                    ))
                }
            },
        ),
        "eq" => match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("preamp") => Command::EqPreamp(
                args.get(2)
                    .map(|s| s.trim_end_matches(|c: char| c.is_ascii_alphabetic()))
                    .and_then(|s| s.parse::<f32>().ok())
                    .filter(|v| (-12.0..=12.0).contains(v))
                    .ok_or("preamp must be between -12 and 12 (dB)")?,
            ),
            Some(other) => return Err(format!("unknown eq action `{other}` (preamp)")),
            None => return Err("missing eq action (preamp)".into()),
        },
        "cast" => Command::Cast(
            match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                None | Some("show" | "list") => CastArg::Show,
                Some("scan") => CastArg::Scan,
                Some("off" | "stop" | "local") => CastArg::Off,
                Some(_) => CastArg::To(rest().trim().to_string()),
            },
        ),
        "recognize" | "shazam" => Command::Recognize(
            match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                None => RecognizeArg::Listen(None),
                Some("system" | "computer") => RecognizeArg::Listen(Some("system")),
                Some("mic" | "microphone") => RecognizeArg::Listen(Some("mic")),
                Some("stop") => RecognizeArg::Stop,
                Some("show" | "state") => RecognizeArg::Show,
                Some(other) => {
                    return Err(format!(
                        "unknown recognize action `{other}` (system|mic|stop|show)"
                    ))
                }
            },
        ),
        "info" => Command::Info(
            match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                None => InfoArg::Song(None),
                Some("song" | "track") => {
                    InfoArg::Song(args.get(2).map(|s| s.to_string()).filter(|s| !s.is_empty()))
                }
                Some(kind @ ("album" | "artist")) => {
                    let what = args[2..].join(" ").trim().to_string();
                    if what.is_empty() {
                        return Err(format!("missing {kind} id"));
                    }
                    if kind == "album" {
                        InfoArg::Album(what)
                    } else {
                        InfoArg::Artist(what)
                    }
                }
                Some("show" | "state") => InfoArg::Show,
                Some("close") => InfoArg::Close,
                Some(other) => {
                    return Err(format!(
                        "unknown info action `{other}` (song|album|artist|show|close)"
                    ))
                }
            },
        ),
        "save-to" => Command::SaveTo(
            match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                None => SaveToArg::Song(None),
                Some("song" | "track") => {
                    SaveToArg::Song(args.get(2).map(|s| s.to_string()).filter(|s| !s.is_empty()))
                }
                Some("filter" | "search") => SaveToArg::Filter(args[2..].join(" ")),
                Some(kind @ ("album" | "playlist" | "add" | "remove" | "new")) => {
                    let what = args[2..].join(" ").trim().to_string();
                    if what.is_empty() {
                        return Err(format!(
                            "missing {}",
                            match kind {
                                "album" => "album id",
                                "playlist" => "playlist id",
                                "new" => "playlist title",
                                _ => "playlist",
                            }
                        ));
                    }
                    match kind {
                        "album" => SaveToArg::Album(what),
                        "playlist" => SaveToArg::Playlist(what),
                        "add" => SaveToArg::Add(what),
                        "new" => SaveToArg::New(what),
                        _ => SaveToArg::Remove(what),
                    }
                }
                Some("show" | "state") => SaveToArg::Show,
                Some("close") => SaveToArg::Close,
                Some(other) => {
                    return Err(format!(
                        "unknown save-to action `{other}` (song|album|playlist|filter|add|remove|new|show|close)"
                    ))
                }
            },
        ),
        "sign-in" | "login" => Command::SignIn(
            match args.get(1).map(|s| s.to_ascii_lowercase()).as_deref() {
                None => None,
                Some("keep") => Some(SignInLibrary::Keep),
                Some("fresh") => Some(SignInLibrary::Fresh),
                Some(other) => {
                    return Err(format!(
                        "unknown sign-in library choice `{other}` (keep|fresh)"
                    ))
                }
            },
        ),
        "show" => Command::Show,
        "quit" | "exit" => Command::Quit,
        other => return Err(format!("unknown command `{other}` (try `help`)")),
    };
    Ok(c)
}

/// Whether the app should listen: `--control` on the command line or
/// `YUTU_CONTROL` set to a truthy value.
pub fn enabled_from(args: &[String], env: Option<&str>) -> bool {
    args.iter().any(|a| a == "--control")
        || env.is_some_and(|v| !matches!(v.trim(), "" | "0" | "false" | "off"))
}

/// Socket path: `YUTU_CONTROL_SOCKET` wins, else a per-user directory
/// under `XDG_RUNTIME_DIR` (Linux) or the per-user temp dir (macOS
/// `TMPDIR` is already private), suffixed with the user name so two
/// accounts sharing `/tmp` never collide.
pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("YUTU_CONTROL_SOCKET").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    socket_dir().join("control.sock")
}

pub(crate) fn socket_dir() -> PathBuf {
    if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR").filter(|p| !p.is_empty()) {
        return PathBuf::from(rt).join("yutu-mux");
    }
    let user = std::env::var("USER").unwrap_or_else(|_| "user".into());
    std::env::temp_dir().join(format!("yutu-mux-{user}"))
}

/// Default screenshot file when the caller names none.
pub fn default_screenshot_path() -> PathBuf {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default();
    std::env::temp_dir().join(format!("yutu-mux-screenshot-{ts}.png"))
}

/// Encode one request line (no trailing newline).
pub fn request_line(args: &[String]) -> String {
    serde_json::json!({ "args": args }).to_string()
}

/// Decode one request line into its words.
pub fn decode_request(line: &str) -> Result<Vec<String>, String> {
    let v: serde_json::Value =
        serde_json::from_str(line).map_err(|e| format!("bad request json: {e}"))?;
    let arr = v
        .get("args")
        .and_then(|a| a.as_array())
        .ok_or("request needs an `args` array")?;
    arr.iter()
        .map(|a| match a {
            serde_json::Value::String(s) => Ok(s.clone()),
            serde_json::Value::Number(n) => Ok(n.to_string()),
            _ => Err("args must be strings".to_string()),
        })
        .collect()
}

/// Encode one reply line (no trailing newline).
pub fn reply_line(result: &Result<serde_json::Value, String>) -> String {
    match result {
        Ok(data) => serde_json::json!({ "ok": true, "data": data }),
        Err(e) => serde_json::json!({ "ok": false, "error": e }),
    }
    .to_string()
}

/// Decode one reply line back into a result.
pub fn decode_reply(line: &str) -> Result<serde_json::Value, String> {
    let v: serde_json::Value =
        serde_json::from_str(line).map_err(|e| format!("bad reply json: {e}"))?;
    if v.get("ok").and_then(|o| o.as_bool()) == Some(true) {
        Ok(v.get("data").cloned().unwrap_or(serde_json::Value::Null))
    } else {
        Err(v
            .get("error")
            .and_then(|e| e.as_str())
            .unwrap_or("unknown error")
            .to_string())
    }
}

/// Blocking client: send one request, read one reply.
#[cfg(unix)]
pub fn call(path: &std::path::Path, args: &[String]) -> Result<serde_json::Value, String> {
    use std::io::{BufRead, BufReader, Write};
    let mut stream = std::os::unix::net::UnixStream::connect(path).map_err(|e| {
        format!(
            "cannot reach yutu-mux at {} ({e}); start it with --control or YUTU_CONTROL=1",
            path.display()
        )
    })?;
    // Screenshots and slow pages can take a while; never hang forever.
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(30)));
    let mut line = request_line(args);
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .map_err(|e| format!("send failed: {e}"))?;
    let mut reply = String::new();
    BufReader::new(stream)
        .read_line(&mut reply)
        .map_err(|e| format!("no reply: {e}"))?;
    if reply.trim().is_empty() {
        return Err("app closed the connection without replying".into());
    }
    decode_reply(reply.trim())
}

/// Prepare the socket location before binding: a private `0700`
/// directory, and a stale socket file removed only when nothing answers
/// on it (a live instance keeps its socket: returns an error instead).
#[cfg(unix)]
pub fn prepare_socket(path: &std::path::Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        // Only tighten directories we own (the default location);
        // a custom YUTU_CONTROL_SOCKET parent is the caller's choice.
        if std::env::var_os("YUTU_CONTROL_SOCKET").is_none() {
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
    }
    if path.exists() {
        if std::os::unix::net::UnixStream::connect(path).is_ok() {
            return Err(format!(
                "another instance already listens on {}",
                path.display()
            ));
        }
        std::fs::remove_file(path).map_err(|e| format!("remove stale socket: {e}"))?;
    }
    Ok(())
}

/// Restrict a freshly bound socket to its owner.
#[cfg(unix)]
pub fn secure_socket(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn parses_playlist_sync() {
        assert_eq!(
            parse_command(&words("playlist-sync u3 upload")).unwrap(),
            Command::PlaylistSync("u3".into(), PlaylistSyncArg::Upload)
        );
        assert_eq!(
            parse_command(&words("playlist-sync PLabc STOP")).unwrap(),
            Command::PlaylistSync("PLabc".into(), PlaylistSyncArg::Stop)
        );
        assert!(parse_command(&words("playlist-sync PLabc")).is_err());
        assert!(parse_command(&words("playlist-sync PLabc delete")).is_err());
    }

    #[test]
    fn parses_downloads() {
        let parse = |line: &str| parse_command(&words(line));
        assert_eq!(parse("download").unwrap(), Command::Download(None));
        assert_eq!(
            parse("download album:MPREb_1").unwrap(),
            Command::Download(Some("album:MPREb_1".into()))
        );
        assert_eq!(
            parse("download remove playlist:u3").unwrap(),
            Command::RemoveDownload("playlist:u3".into())
        );
        assert!(parse("download remove").is_err());
        assert_eq!(
            parse("download playlist off").unwrap(),
            Command::DownloadsPlaylist(Some(false))
        );
        assert_eq!(
            parse("download videos").unwrap(),
            Command::DownloadVideos(None)
        );
        assert_eq!(
            parse("download quality 480p").unwrap(),
            Command::DownloadQuality(480)
        );
        assert!(parse("download quality 999").is_err());
        assert_eq!(
            parse("download folder /mnt/my music").unwrap(),
            Command::DownloadFolder(Some("/mnt/my music".into()))
        );
        assert_eq!(
            parse("download clear videos").unwrap(),
            Command::ClearDownloads { videos: true }
        );
        assert!(parse("download clear").is_err());
    }

    #[test]
    fn parses_settings_and_account_menu() {
        assert_eq!(
            parse_command(&words("settings")),
            Ok(Command::Settings(SettingsArg::Open(None)))
        );
        assert_eq!(
            parse_command(&words("settings Lyrics")),
            Ok(Command::Settings(SettingsArg::Open(Some("lyrics".into()))))
        );
        assert_eq!(
            parse_command(&words("settings search dark theme")),
            Ok(Command::Settings(SettingsArg::Search("dark theme".into())))
        );
        assert_eq!(
            parse_command(&words("settings close")),
            Ok(Command::Settings(SettingsArg::Close))
        );
        assert_eq!(
            parse_command(&words("keys")),
            Ok(Command::Keys(KeysArg::List))
        );
        assert_eq!(
            parse_command(&words("keys set next ctrl+n f9")),
            Ok(Command::Keys(KeysArg::Set(
                "next".into(),
                vec!["ctrl+n".into(), "f9".into()]
            )))
        );
        assert_eq!(
            parse_command(&words("keys set like none")),
            Ok(Command::Keys(KeysArg::Set("like".into(), vec![])))
        );
        assert!(parse_command(&words("keys set like")).is_err());
        assert_eq!(
            parse_command(&words("keys reset")),
            Ok(Command::Keys(KeysArg::Reset(None)))
        );
        assert_eq!(
            parse_command(&words("keys press mute")),
            Ok(Command::Keys(KeysArg::Press("mute".into())))
        );
        assert_eq!(
            parse_command(&words("keys record mute 1")),
            Ok(Command::Keys(KeysArg::Record("mute".into(), 1)))
        );
        assert_eq!(
            parse_command(&words("keys hints on")),
            Ok(Command::Keys(KeysArg::Hints(Some(true))))
        );
        assert!(parse_command(&words("keys frob")).is_err());
        assert_eq!(
            parse_command(&words("account-menu")),
            Ok(Command::AccountMenu(None))
        );
        assert_eq!(
            parse_command(&words("account-menu off")),
            Ok(Command::AccountMenu(Some(false)))
        );
    }

    #[test]
    fn parses_core_commands() {
        assert_eq!(
            parse_command(&words("to-autoplay abc")),
            Ok(Command::ToAutoplay("abc".into()))
        );
        assert!(parse_command(&words("to-autoplay")).is_err());
        assert_eq!(
            parse_command(&words("cast")),
            Ok(Command::Cast(CastArg::Show))
        );
        assert_eq!(
            parse_command(&words("cast scan")),
            Ok(Command::Cast(CastArg::Scan))
        );
        assert_eq!(
            parse_command(&words("cast off")),
            Ok(Command::Cast(CastArg::Off))
        );
        assert_eq!(
            parse_command(&words("cast Living Room")),
            Ok(Command::Cast(CastArg::To("Living Room".into())))
        );
        assert_eq!(
            parse_command(&words("recognize")),
            Ok(Command::Recognize(RecognizeArg::Listen(None)))
        );
        assert_eq!(
            parse_command(&words("recognize Mic")),
            Ok(Command::Recognize(RecognizeArg::Listen(Some("mic"))))
        );
        assert_eq!(
            parse_command(&words("recognize system")),
            Ok(Command::Recognize(RecognizeArg::Listen(Some("system"))))
        );
        assert_eq!(
            parse_command(&words("recognize show")),
            Ok(Command::Recognize(RecognizeArg::Show))
        );
        assert!(parse_command(&words("recognize loud")).is_err());
        assert_eq!(
            parse_command(&words("info")),
            Ok(Command::Info(InfoArg::Song(None)))
        );
        assert_eq!(
            parse_command(&words("info song abc123")),
            Ok(Command::Info(InfoArg::Song(Some("abc123".into()))))
        );
        assert_eq!(
            parse_command(&words("info artist Daft Punk")),
            Ok(Command::Info(InfoArg::Artist("Daft Punk".into())))
        );
        assert_eq!(
            parse_command(&words("info album MPREb_x")),
            Ok(Command::Info(InfoArg::Album("MPREb_x".into())))
        );
        assert_eq!(
            parse_command(&words("info close")),
            Ok(Command::Info(InfoArg::Close))
        );
        assert!(parse_command(&words("info album")).is_err());
    }

    #[test]
    fn parses_save_to() {
        assert_eq!(
            parse_command(&words("save-to")),
            Ok(Command::SaveTo(SaveToArg::Song(None)))
        );
        assert_eq!(
            parse_command(&words("save-to song abc123")),
            Ok(Command::SaveTo(SaveToArg::Song(Some("abc123".into()))))
        );
        assert_eq!(
            parse_command(&words("save-to album MPREb_x")),
            Ok(Command::SaveTo(SaveToArg::Album("MPREb_x".into())))
        );
        assert_eq!(
            parse_command(&words("save-to playlist PLx")),
            Ok(Command::SaveTo(SaveToArg::Playlist("PLx".into())))
        );
        assert!(parse_command(&words("save-to playlist")).is_err());
        assert_eq!(
            parse_command(&words("queue-playlist PLx")),
            Ok(Command::QueuePlaylist("PLx".into(), false))
        );
        assert_eq!(
            parse_command(&words("queue-playlist PLx next")),
            Ok(Command::QueuePlaylist("PLx".into(), true))
        );
        assert!(parse_command(&words("queue-playlist")).is_err());
        assert!(parse_command(&words("queue-playlist PLx later")).is_err());
        assert_eq!(
            parse_command(&words("save-to add Night chill")),
            Ok(Command::SaveTo(SaveToArg::Add("Night chill".into())))
        );
        assert_eq!(
            parse_command(&words("save-to remove u3")),
            Ok(Command::SaveTo(SaveToArg::Remove("u3".into())))
        );
        assert_eq!(
            parse_command(&words("save-to new Gym mix")),
            Ok(Command::SaveTo(SaveToArg::New("Gym mix".into())))
        );
        assert!(parse_command(&words("save-to new")).is_err());
        assert_eq!(
            parse_command(&words("save-to filter")),
            Ok(Command::SaveTo(SaveToArg::Filter(String::new())))
        );
        assert_eq!(
            parse_command(&words("save-to close")),
            Ok(Command::SaveTo(SaveToArg::Close))
        );
        assert!(parse_command(&words("save-to add")).is_err());
        assert!(parse_command(&words("save-to album")).is_err());
        assert!(parse_command(&words("save-to lyrics")).is_err());
        assert!(parse_command(&words("info lyrics")).is_err());
        assert_eq!(parse_command(&words("state")), Ok(Command::State));
        assert_eq!(
            parse_command(&words("search daft punk")),
            Ok(Command::Search("daft punk".into()))
        );
        assert_eq!(
            parse_command(&words("save-queue Road trip")),
            Ok(Command::SaveQueue(Some("Road trip".into())))
        );
        assert_eq!(
            parse_command(&words("save-queue")),
            Ok(Command::SaveQueue(None))
        );
        assert_eq!(parse_command(&words("seek 42.5")), Ok(Command::Seek(42.5)));
        assert_eq!(
            parse_command(&words("play-result 3")),
            Ok(Command::PlayResult(3))
        );
        assert_eq!(parse_command(&words("shuffle")), Ok(Command::Shuffle(None)));
        assert_eq!(parse_command(&words("level")), Ok(Command::Level(None)));
        assert_eq!(parse_command(&words("karaoke")), Ok(Command::Karaoke(None)));
        assert_eq!(
            parse_command(&words("karaoke on")),
            Ok(Command::Karaoke(Some(true)))
        );
        assert_eq!(
            parse_command(&words("karaoke vocals 0.25")),
            Ok(Command::KaraokeVocals(0.25))
        );
        assert!(parse_command(&words("karaoke vocals 2")).is_err());
        assert!(parse_command(&words("karaoke vocals")).is_err());
        assert!(parse_command(&words("karaoke loud")).is_err());
        assert_eq!(
            parse_command(&words("karaoke cpu on")),
            Ok(Command::KaraokeCpu(Some(true)))
        );
        assert_eq!(
            parse_command(&words("karaoke cpu")),
            Ok(Command::KaraokeCpu(None))
        );
        assert_eq!(
            parse_command(&words("karaoke lead off")),
            Ok(Command::KaraokeLead(Some(false)))
        );
        assert_eq!(
            parse_command(&words("level off")),
            Ok(Command::Level(Some(false)))
        );
        assert_eq!(
            parse_command(&words("shuffle on")),
            Ok(Command::Shuffle(Some(true)))
        );
        assert_eq!(
            parse_command(&words("repeat one")),
            Ok(Command::Repeat(Some(RepeatArg::One)))
        );
        assert_eq!(
            parse_command(&words("resize 800 600")),
            Ok(Command::Resize(800.0, 600.0))
        );
        assert_eq!(parse_command(&words("like")), Ok(Command::Like(None)));
        assert_eq!(parse_command(&words("link")), Ok(Command::Link(None)));
        assert_eq!(
            parse_command(&words("subscribe UCx on")),
            Ok(Command::Subscribe("UCx".into(), Some(true)))
        );
        assert_eq!(
            parse_command(&words("hide-artist UCx")),
            Ok(Command::HideArtist("UCx".into(), None))
        );
        assert!(parse_command(&words("subscribe")).is_err());
        assert_eq!(
            parse_command(&words("search-history")),
            Ok(Command::SearchHistory(None))
        );
        assert_eq!(
            parse_command(&words("search-history remove old yellow bricks")),
            Ok(Command::SearchHistory(Some("old yellow bricks".into())))
        );
        assert!(parse_command(&words("search-history remove")).is_err());
        assert!(parse_command(&words("search-history clear")).is_err());
        assert_eq!(
            parse_command(&words("link dQw4w9WgXcQ")),
            Ok(Command::Link(Some("dQw4w9WgXcQ".into())))
        );
        assert_eq!(parse_command(&words("quit")), Ok(Command::Quit));
        assert_eq!(
            parse_command(&words("video")),
            Ok(Command::Video(VideoArg::Show(None)))
        );
        assert_eq!(
            parse_command(&words("video song")),
            Ok(Command::Video(VideoArg::Show(Some(false))))
        );
        assert_eq!(
            parse_command(&words("video fullscreen off")),
            Ok(Command::Video(VideoArg::Fullscreen(Some(false))))
        );
        assert_eq!(
            parse_command(&words("video pip")),
            Ok(Command::Video(VideoArg::Pip(None)))
        );
        assert_eq!(
            parse_command(&words("video quality 1080p")),
            Ok(Command::Video(VideoArg::Quality(1080)))
        );
        assert!(parse_command(&words("video quality 999")).is_err());
        assert!(parse_command(&words("video quality")).is_err());
        assert!(parse_command(&words("video sideways")).is_err());
        assert_eq!(parse_command(&words("sign-in")), Ok(Command::SignIn(None)));
        assert_eq!(
            parse_command(&words("sign-in keep")),
            Ok(Command::SignIn(Some(SignInLibrary::Keep)))
        );
        assert_eq!(
            parse_command(&words("login FRESH")),
            Ok(Command::SignIn(Some(SignInLibrary::Fresh)))
        );
        assert!(parse_command(&words("sign-in maybe")).is_err());
        assert_eq!(parse_command(&words("show")), Ok(Command::Show));
        assert_eq!(parse_command(&words("float")), Ok(Command::Float(None)));
        assert_eq!(
            parse_command(&words("float on")),
            Ok(Command::Float(Some(true)))
        );
        assert_eq!(
            parse_command(&words("tile")),
            Ok(Command::Float(Some(false)))
        );
        assert_eq!(
            parse_command(&words("screenshot /tmp/a.png")),
            Ok(Command::Screenshot(Some("/tmp/a.png".into())))
        );
        assert_eq!(
            parse_command(&words("mini")),
            Ok(Command::Mini(MiniArg::Toggle))
        );
        assert_eq!(
            parse_command(&words("mini lyrics on")),
            Ok(Command::Mini(MiniArg::Lyrics(Some(true))))
        );
        assert_eq!(
            parse_command(&words("mini screenshot /tmp/m.png")),
            Ok(Command::Mini(MiniArg::Screenshot(Some(
                "/tmp/m.png".into()
            ))))
        );
        assert!(parse_command(&words("mini fly")).is_err());
        assert_eq!(
            parse_command(&words("lyrics romaji on")),
            Ok(Command::LyricsRomaji(Some(true)))
        );
        assert_eq!(
            parse_command(&words("lyrics romaji")),
            Ok(Command::LyricsRomaji(None))
        );
        assert_eq!(
            parse_command(&words("lyrics translate off")),
            Ok(Command::LyricsTranslate(Some(false)))
        );
        assert_eq!(
            parse_command(&words("lyrics translate-lang ZH-tw")),
            Ok(Command::LyricsTranslateLang(Some("zh-TW".into())))
        );
        assert_eq!(
            parse_command(&words("lyrics translate-lang default")),
            Ok(Command::LyricsTranslateLang(None))
        );
        assert!(parse_command(&words("lyrics translate-lang klingon")).is_err());
        assert_eq!(
            parse_command(&words("lyrics follow")),
            Ok(Command::LyricsFollow)
        );
        assert_eq!(
            parse_command(&words("lyrics size bigger")),
            Ok(Command::LyricsSize(1))
        );
        assert_eq!(
            parse_command(&words("lyrics size reset")),
            Ok(Command::LyricsSize(0))
        );
        assert!(parse_command(&words("lyrics size huge")).is_err());
        assert_eq!(
            parse_command(&words("np-tab Related")),
            Ok(Command::NpTab("related".into()))
        );
        assert!(parse_command(&words("np-tab video")).is_err());
        assert_eq!(
            parse_command(&words("strip next 2")),
            Ok(Command::Strip(true, 2))
        );
        assert_eq!(
            parse_command(&words("strip prev")),
            Ok(Command::Strip(false, 0))
        );
        assert!(parse_command(&words("strip")).is_err());
        assert!(parse_command(&words("strip next x")).is_err());
        assert_eq!(
            parse_command(&words("lyrics follow")),
            Ok(Command::LyricsFollow)
        );
        assert_eq!(
            parse_command(&words("lyrics size bigger")),
            Ok(Command::LyricsSize(1))
        );
        assert_eq!(
            parse_command(&words("lyrics size reset")),
            Ok(Command::LyricsSize(0))
        );
        assert!(parse_command(&words("lyrics size huge")).is_err());
        assert_eq!(
            parse_command(&words("np-tab Related")),
            Ok(Command::NpTab("related".into()))
        );
        assert!(parse_command(&words("np-tab video")).is_err());
        assert_eq!(
            parse_command(&words("report-plays off")),
            Ok(Command::ReportPlays(Some(false)))
        );
        assert_eq!(
            parse_command(&words("report-plays")),
            Ok(Command::ReportPlays(None))
        );
        assert_eq!(
            parse_command(&words("sync-queue on")),
            Ok(Command::SyncQueue(Some(true)))
        );
        assert_eq!(
            parse_command(&words("sync-queue continue")),
            Ok(Command::QueueOffer(true))
        );
        assert_eq!(
            parse_command(&words("scrobble on")),
            Ok(Command::Scrobble(Some(true)))
        );
        assert_eq!(
            parse_command(&words("hide-explicit on")),
            Ok(Command::HideExplicit(Some(true)))
        );
        assert_eq!(
            parse_command(&words("hide-explicit")),
            Ok(Command::HideExplicit(None))
        );
        assert_eq!(
            parse_command(&words("discord off")),
            Ok(Command::Discord(Some(false)))
        );
        assert_eq!(parse_command(&words("discord")), Ok(Command::Discord(None)));
        assert_eq!(
            parse_command(&words("log-volume on")),
            Ok(Command::LogVolume(Some(true)))
        );
        assert_eq!(
            parse_command(&words("log-volume")),
            Ok(Command::LogVolume(None))
        );
        assert_eq!(
            parse_command(&words("autoplay off")),
            Ok(Command::Autoplay(Some(false)))
        );
        assert_eq!(
            parse_command(&words("autoplay")),
            Ok(Command::Autoplay(None))
        );
        assert_eq!(
            parse_command(&words("search-filter Featured")),
            Ok(Command::SearchFilter("featured".into()))
        );
        assert!(parse_command(&words("search-filter podcasts")).is_err());
        assert!(parse_command(&words("search-filter")).is_err());
        assert!(parse_command(&words("lyrics")).is_err());
        assert_eq!(
            parse_command(&words("home reload")),
            Ok(Command::Home(HomeArg::Reload))
        );
        assert_eq!(
            parse_command(&words("home chip Feel good")),
            Ok(Command::Home(HomeArg::Chip(Some("Feel good".into()))))
        );
        assert_eq!(
            parse_command(&words("home chip OFF")),
            Ok(Command::Home(HomeArg::Chip(None)))
        );
        assert!(parse_command(&words("home chip")).is_err());
        assert!(parse_command(&words("home")).is_err());
        assert_eq!(
            parse_command(&words("theme")),
            Ok(Command::Theme(ThemeArg::List))
        );
        assert_eq!(
            parse_command(&words("theme set nord")),
            Ok(Command::Theme(ThemeArg::Set("nord".into())))
        );
        assert_eq!(
            parse_command(&words("theme reload")),
            Ok(Command::Theme(ThemeArg::Reload))
        );
        assert_eq!(
            parse_command(&words("theme import /tmp/my theme.rics")),
            Ok(Command::Theme(ThemeArg::Import(
                "/tmp/my theme.rics".into()
            )))
        );
        assert!(parse_command(&words("theme import")).is_err());
        assert_eq!(
            parse_command(&words("theme store")),
            Ok(Command::Theme(ThemeArg::Store(None)))
        );
        assert_eq!(
            parse_command(&words("theme store spotlight")),
            Ok(Command::Theme(ThemeArg::Store(Some("spotlight".into()))))
        );
        assert_eq!(
            parse_command(&words("theme skins green dragon")),
            Ok(Command::Theme(ThemeArg::Skins("green dragon".into())))
        );
        let md5 = "5e4f10275dcb1fb211d4a8b4f1bda236";
        assert_eq!(
            parse_command(&words(&format!("theme skin {md5}"))),
            Ok(Command::Theme(ThemeArg::Skin(md5.into())))
        );
        assert!(parse_command(&words("theme skin ../x")).is_err());
        assert_eq!(
            parse_command(&words("theme art off")),
            Ok(Command::Theme(ThemeArg::AccentFromArt(Some(false))))
        );
        assert_eq!(
            parse_command(&words("theme size 1.5x")),
            Ok(Command::Theme(ThemeArg::SkinSize(1.5)))
        );
        assert!(parse_command(&words("theme size 5")).is_err());
        assert_eq!(
            parse_command(&words("theme size 2")),
            Ok(Command::Theme(ThemeArg::SkinSize(2.0)))
        );
        assert!(parse_command(&words("theme set")).is_err());
        assert_eq!(
            parse_command(&words("theme backdrop mica-alt")),
            Ok(Command::Theme(ThemeArg::Backdrop(
                crate::backdrop::WindowBackdrop::MicaAlt
            )))
        );
        assert_eq!(
            parse_command(&words("theme backdrop OFF")),
            Ok(Command::Theme(ThemeArg::Backdrop(
                crate::backdrop::WindowBackdrop::Off
            )))
        );
        assert!(parse_command(&words("theme backdrop")).is_err());
        assert!(parse_command(&words("theme backdrop blur")).is_err());
        assert_eq!(
            parse_command(&words("eq preamp -3.5")),
            Ok(Command::EqPreamp(-3.5))
        );
        assert_eq!(
            parse_command(&words("eq preamp 6dB")),
            Ok(Command::EqPreamp(6.0))
        );
        assert!(parse_command(&words("eq preamp 20")).is_err());
        assert!(parse_command(&words("eq")).is_err());
        assert!(parse_command(&words("theme paint")).is_err());
        assert!(parse_command(&words("lyrics karaoke")).is_err());
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse_command(&[]).is_err());
        assert!(parse_command(&words("search")).is_err());
        assert!(parse_command(&words("volume 2")).is_err());
        assert!(parse_command(&words("seek -1")).is_err());
        assert!(parse_command(&words("seek nan")).is_err());
        assert!(parse_command(&words("resize 0 10")).is_err());
        assert!(parse_command(&words("shuffle maybe")).is_err());
        assert!(parse_command(&words("play")).is_err());
        assert!(parse_command(&words("frobnicate")).is_err());
    }

    #[test]
    fn wire_round_trip() {
        let args = words("seek 10");
        assert_eq!(decode_request(&request_line(&args)), Ok(args));
        // Numbers are accepted as words for hand-written clients.
        assert_eq!(
            decode_request(r#"{"args":["jump",2]}"#),
            Ok(words("jump 2"))
        );
        assert!(decode_request("{}").is_err());
        let ok = Ok(serde_json::json!({"a": 1}));
        assert_eq!(decode_reply(&reply_line(&ok)), ok);
        let err: Result<serde_json::Value, String> = Err("nope".into());
        assert_eq!(decode_reply(&reply_line(&err)), err);
    }

    #[test]
    fn opt_in_switch() {
        assert!(!enabled_from(&[], None));
        assert!(!enabled_from(&[], Some("0")));
        assert!(!enabled_from(&[], Some("")));
        assert!(enabled_from(&[], Some("1")));
        assert!(enabled_from(&words("yutu-mux --control"), None));
    }

    #[test]
    fn help_lists_every_command() {
        for w in [
            "ping",
            "state",
            "queue",
            "results",
            "playlists",
            "page",
            "search",
            "play-result",
            "play-playlist",
            "queue-playlist",
            "radio",
            "seek",
            "volume",
            "shuffle",
            "repeat",
            "enqueue",
            "play-next",
            "jump",
            "remove",
            "to-autoplay",
            "clear-queue",
            "save-queue",
            "level",
            "like",
            "link",
            "subscribe",
            "search-history",
            "hide-artist",
            "nav",
            "now-playing",
            "fullscreen",
            "library",
            "queue-panel",
            "escape",
            "resize",
            "screenshot",
            "float",
            "mini",
            "show",
            "lyrics romaji",
            "lyrics translate",
            "lyrics translate-lang",
            "lyrics follow",
            "lyrics size",
            "np-tab",
            "strip",
            "report-plays",
            "sync-queue",
            "home reload",
            "home chip",
            "hide-explicit",
            "download [id]",
            "download remove",
            "download playlist",
            "scrobble",
            "discord",
            "log-volume",
            "karaoke",
            "karaoke vocals",
            "karaoke cpu",
            "karaoke lead",
            "theme backdrop",
            "theme import",
            "theme store",
            "autoplay",
            "search-filter",
            "recognize",
            "info album",
            "save-to album",
            "save-to playlist",
            "quit",
            "sign-in",
        ] {
            assert!(HELP.contains(w), "help misses {w}");
        }
    }
}
