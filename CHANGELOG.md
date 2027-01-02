# Changelog

## Unreleased

### Added

- Themes show as cards with a picture in Settings, Appearance, with a
  search over installed themes, Better Lyrics themes and Winamp skins (#282).
- Import Better Lyrics themes and Winamp Skin Museum skins with a click
  (`ctl theme store`, `ctl theme skins`), or a `.css` / `.rics` file (#282).
- Themes can change the lyrics, Now Playing, the player bar, hover colors,
  background gradients and see-through blur (`docs/THEMES.md`, #282).
- Hold Alt and drag over any text to select it, then press Ctrl+C
  (Cmd+C on macOS) to copy it (#283).

### Changed

- The player bar is see-through with a blur, its seek line runs along the top
  edge, and the heart and menu sit beside the song name (#282).
- Fonts change right away, without a restart (#282).
- The Settings dialog is bigger and grows with the window (#282).

## 0.4.5 - 2026-12-31

### Added

- Your queue follows your account: continue on YouTube Music (app or
  web) or on another device with this app, and the other way round when
  the app opens, or from a dialog when it was already open and silent.
  Switch it off in Settings, Account (`ctl sync-queue`, #276).

### Changed

- The update dialog is bigger and shows the release notes formatted, and
  in full instead of cut short.
- Long titles in right-click menus are trimmed to two lines (#278).
- Buttons and pickers share one size and spacing, and every dialog
  ends with its buttons on the right, the main one last (#278).

## 0.4.4 - 2026-12-30

### Added

- Arrow buttons on every row that scrolls sideways (Home, Explore,
  artists, Related), and a "More" button on Home rows that have a full
  page, like Listen again (`ctl strip`, #273).
- Explore in the sidebar: YouTube Music's new releases, charts, top or
  trending songs, and moods & genres (`ctl nav explore`, #267).
- Karaoke: a switch in the Now Playing menu separates the singer's
  voice from the music with an AI model (on the GPU when there is one)
  and lowers it with a Vocals slider, leaving the music untouched.
  Turning it on or off never interrupts the song; Settings can run it
  on the CPU instead. The engine downloads once (about 50 MB) on first
  use (mpv only, `ctl karaoke`, #263). "Lead vocal only" on the Vocals
  page keeps the backing vocals (a 53 MB model, downloaded when first used).
- Downloads: save songs, playlists and albums from their right-click
  menu, lyrics and covers included, and play them without a connection.
  Saved playlists stay up to date and show an icon in their header (#266).
- Downloads playlist: every saved song in one automatic playlist (#266).
- Settings, Downloads: change the download folder (one folder per
  playlist and album), save music videos too at the quality you pick, see
  the space used and free,
  and clear everything, the videos or single items (#266).
- Library: a new sidebar page with your playlists, songs, albums and
  artists, and a Downloads tab (#266).
- Offline mode: without a connection the app stops asking the network,
  shows an icon beside the search bar and plays your saved songs; it
  catches up once you are back (#266).
- Number keys jump through the song: `0` goes to the start, `5` to 50%,
  `9` to 90%. Change them in Settings, Shortcuts (#264).
- Playlists show each song's album when the window is wide enough (#268).
- Queue and Autoplay songs show a `⋮` button on hover that opens their
  menu (#268).

### Changed

- Pages are a little wider on large windows, so rows show seven whole
  cards (#273).
- Click a music video to pause or play it, in Now Playing and full
  screen (#270).
- Music videos show a loading spinner while they catch up after you jump
  to another part of the song (#270).
- The next song in the queue downloads ahead of time, so it starts at
  once when you press Next (about 8 MB for four minutes of Premium audio, #269).
- The queue uses its full width, and Autoplay songs have dividers too (#268).
- Now Playing: Related, Comments and Up next reach the right edge
  instead of being cut by a wide margin (#268).
- Lyrics: only the highlighted verse is bigger; the lines around it no
  longer grow (#268).
- History moved from the sidebar to the profile menu (top right) and a
  button on the Library page (#266).
- A calmer, more consistent look: matching title sizes, chips and
  spacing, red kept for playback and selection, and errors in amber (#272).
- "Clear queue" is a quieter button (#272).
- Settings: Sign out sits beside your profile and Sync now beside its
  title, the ListenBrainz token field has a label, and karaoke's CPU
  switch is with the other Playback switches (#272).

### Fixed

- Settings: searching for one shortcut shows only the shortcuts that
  match, not the whole list (#272).
- Music videos open again when YouTube asks to confirm you're not a bot
  (signed in) and at 360p, and the Song / Video switch stays if a
  video fails (#270).
- When a song or video fails because yt-dlp is out of date, the app gets
  the latest version in the background (#271).
- macOS: the app no longer closes by itself when it opens or plays a
  song without a connection (#266).
- Bold and medium text uses the app's own font instead of whichever one
  the system had (#272).
- Long song titles in Home, Explore, Related and Autoplay end in "…"
  instead of being cut mid-letter (#272).

### Removed

- The old local Home (Jump back in, Made for you): Home is always
  YouTube Music's own, also without a connection once it loaded (#272).

## 0.4.3 - 2026-12-27

### Added

- ListenBrainz now shows what is playing, and your likes and dislikes
  show there as loved and hated songs (#249).
- Discord presence: turn on Show on Discord in Settings to share the
  song you are playing on your Discord profile (#248).
- Move songs from the queue to Autoplay: drag them onto the Autoplay
  list or pick Move to autoplay in the song menu (#247).
- Now Playing shows the "E" label beside the title of explicit songs
  (#254).
- Keyboard shortcuts for playback, volume, seeking, shuffle, repeat,
  favorites and more, and a Shortcuts section in Settings to change
  them (`ctl keys`): `=`/`-` volume, Shift+=/Shift+-/Shift+0 interface scale,
  Ctrl+F search in this page. Hold Alt to see each control's shortcut on it (#256).
- The interface scale now goes down to 50% (#256).
- A reload button next to the back and forward arrows fetches the
  page you are on again; it spins and the page shows its loading
  animation while it loads (#260).
- Windows 11: a Window backdrop setting (Appearance) lets the desktop's
  Mica, Mica Alt or Acrylic material show through the main window (#253).

### Changed

- The Song / Video switch shows only for songs YouTube Music links to
  a music video, as on YouTube Music (#261).
- The Settings section for scrobbling is now called Connections (#249).

### Fixed

- Search popup results light up on hover, and right-clicking a song
  there opens its menu without closing the results (#259).
- Playing songs, importing playlists and opening artist links no longer
  fill your YouTube Music search history (#261).
- Home shows your personal feed right after signing in, not the
  signed-out one (#260).
- Scrobbles count only after you listen to half the song (or 4
  minutes), and now come from every way of playing, not just clicking
  a song in search (#249).
- Windows: songs play again when a Scoop-installed app is on PATH
  (yt-dlp failed every song with "WinError 448") (#251).
- Windows: the mini player's Close leaves the main window minimized
  on the taskbar; only Open brings it to the front (#251).
- Scoop installs the latest release again: every release now updates
  the Scoop manifest, which was stuck on 0.1.0 (#250).
- Lyrics scroll smoothly with the highlighted verse instead of
  catching up in a jump after it moves (#258).
- Lyrics keep auto-scrolling through a brief stall: "Back to autoscroll"
  now only shows after you scroll them yourself (#257).
- Windows: the mini player's cover and controls no longer stretch
  while the lyrics open or close (#252).

### Removed

- Last.fm scrobbling: ListenBrainz is the one scrobbling service.
  Saved Last.fm keys are deleted from the keychain (#249).

## 0.4.2 - 2026-12-26

### Fixed

- Much lower memory use: covers no longer stay in graphics memory
  after they leave the screen, the seek bar no longer keeps a
  window-sized graphics buffer, and freed memory goes back to macOS
  too (#245).
- Lower CPU use while playing: the Winamp skin's spectrum analyzer
  only runs while that skin is open (#245).

## 0.4.1 - 2026-12-26

### Fixed

- Full screen Now Playing: the player bar stays up while its volume
  slider is open, so the volume can be changed (#243).

## 0.4.0 - 2026-12-26

### Added

- Lyrics translation: a translated line under each lyric line, from the
  lyrics' own translation, Better Lyrics or Google Translate (#235).
- Lyrics, translations and romaji are saved on disk, so songs heard
  again need no new requests.
- Pick the translation language in the Now Playing menu; Settings sets
  the default (`ctl lyrics translate`, `ctl lyrics translate-lang`).
- Lyrics from Spicy Lyrics are now used too, so more songs get
  word-by-word lyrics (#241).
- Now Playing tabs: Lyrics, Comments (grayed out when a song has none),
  Related from YouTube Music and, in full screen, Up next (`ctl np-tab`).
- Up next reorders by dragging and carries the Autoplay switch; songs
  already played sit above the current one (#222).
- Click the open Now Playing tab again to glide the cover across the
  whole page; any tab brings the panel back (#222).
- Wide Now Playing keeps its tabs at the top right, by the buttons (#222).
- Full screen Now Playing hides the tabs, full screen button and Song /
  Video switch until the cursor comes near them (#222).
- Now Playing cover: click it to play or pause (a glyph fades in on
  hover); the heart sits inside it, near the bottom (#222).
- Autoplay songs drag to reorder, or into the queue, in the queue
  panel and Up next (#222).
- Now Playing options menu (top right): lyrics provider, romaji, lyrics
  text size (`ctl lyrics size`) and the playing song's actions (#222).
- Settings: Logarithmic volume, for finer volume control when quiet
  (`ctl log-volume`) (#237).
- Search filters follow YouTube Music's own chips for each search, in
  its order, now with Videos and Featured playlists (`ctl search-filter`).
- Search results show the top result's own top songs beside it, like
  YouTube Music.
- The search page glows with the top result's colors, like album and
  artist pages.
- Add to playlist dialog: a New playlist button creates a list that
  already holds the song or album (`ctl save-to new`) (#226).
- Now Playing: click the artist or album name to open its page.
- Artist names on song rows, cards and album pages open the artist page.
- The song playing shows a small animated visualizer on its art (cards,
  song rows, top search result) and on its album page row.
- Better Lyrics as a lyrics provider: community synced lyrics, also
  reachable with the lyrics `< >` switcher.
- Word-by-word lyrics: when Better Lyrics has word timing, each word of
  the current line fills smoothly as it is sung.
- Romanized lyrics from Better Lyrics (Korean, Chinese and more) show
  under each line when the romaji option is on.
- Better Lyrics full catalog: many more songs with word-by-word timing,
  set up quietly in the background (#173).
- Romaji under word-by-word lyrics now fills along with the singing (#173).
- The header shows your YouTube Music profile picture (a placeholder
  when signed out); it opens a menu to sign in or out and open Settings.
- Settings has a search box that finds any setting across sections
  (`ctl settings search`).
- Player bar: a `⋮` button beside the heart opens the playing song's
  menu.
- Menus keep a small gap from the window edges and cast a soft shadow.
- Add to playlist dialog: song and album menus open a searchable list
  of your playlists; tap one to check or uncheck it (`ctl save-to`).
- Playlists you don't own get a menu button in their header, like your
  own playlists.
- Playlist menus offer Play next, Add to queue and Add to playlist, for
  your own and public playlists (`ctl queue-playlist`).
- The app now speaks Portuguese (Brazil), French, German, Italian,
  Russian, Turkish, Indonesian, Japanese, Korean and Simplified Chinese (#217).
- The language follows your system on first launch; Settings switches
  it at any time.
- Search history: focusing the empty search box lists your recent
  YouTube Music searches, synced with your account (#206).
- A trash button removes a search from your YouTube Music search
  history (also `ctl search-history remove`) (#206).
- Song info shows the audio quality of songs played this session,
  such as "AAC · 256 kbps · 44.1 kHz" (#212).
- Autoplay switch in the queue panel: songs related to whatever you
  play (song, album, playlist, artist) follow the queue (`ctl autoplay`) (#211).
- With Autoplay on, more related songs are added as the last one plays,
  so the music never runs out (#211).
- Now Playing: Song / Video switch for songs with a music video. The
  video follows the song instantly, with no break in the sound (#184).
- Music videos go full screen or into a picture-in-picture window from
  the buttons that appear when you hover the video (`ctl video`) (#184).
- Full screen and picture-in-picture videos have their own player
  controls; full screen also picks the quality, 360p to 1080p (#184).
- The picture-in-picture window resizes from its corner on the video's
  shape, and replaces the mini player: only one is open at a time (#184).
- While playing in full screen (Now Playing or a music video), the
  screen stays on and the computer never sleeps (#221).
- Picture-in-picture Close leaves focus where it was; Back to app is
  the button that brings the app forward (#184).
- Video controls slide in from the window edge, and changing the video
  quality switches over within about a second, picture kept (#184).
- Music videos draw without flicker at 720p and 1080p, and pause while
  nothing on screen shows them (#184).
- A music video whose stream breaks off mid-song picks up again instead
  of freezing (#184).
- Song info in the song menu: album, artist, length and the song's
  credits (who performed, wrote and produced it) (#204).
- The lyrics end with the song's credits, like a footnote, when
  YouTube Music knows them (#204).
- Album info and Artist info in the album and artist menus: release,
  length, audience, views and the album notes or artist biography (#204).
- `ctl info` opens the song, album or artist info from scripts (#204).
- Home shows the YouTube Music home built for you (Quick picks, Listen
  again, mixes, new releases...), with the mood chips on top (#190).
- `ctl home reload` and `ctl home chip <name|off>` for the new Home.
- Home has a soft color glow at the top, one color or two matching
  colors, picked fresh at each launch (#190). It drifts slowly, like a
  lava lamp, while Home is on screen (off with animations).
- The cover glows on playlist, album and artist pages and behind Now
  Playing drift like a lava lamp too, in the cover's own colors (#208).
- Playlists show an info icon by the song count when YouTube Music counts
  songs that are private or removed, saying how many cannot play (#200).
- Signing in over an existing library now asks first: keep your
  playlists on this device, or start fresh (#146).
- Playlist pages show whether the list is synced with YouTube Music
  or only on this device (#146).
- Upload a device-only playlist to YouTube Music, or stop syncing one
  and keep a local copy, from the playlist menu (#146).
- Recognize song (experimental): the listen button in the search bar
  names the song playing on your computer or near the microphone.
- A recognized song opens straight in search, with that song as the top
  result (also `ctl recognize`).
- Explicit songs show a small "E" label beside their title (#189).
- Settings > Playback: "Hide explicit songs" keeps them out of search,
  lists and autoplay (off by default, also `ctl hide-explicit`) (#189).
- Now Playing fullscreen: the button at the top right (or `f` / F11)
  fills the screen with art and lyrics; Esc goes back (#196).
- In fullscreen the player bar slides up when the mouse nears the bottom.
- `ctl fullscreen` turns Now Playing fullscreen on or off.
- The library and queue panels open expanded or collapsed as you
  left them last time.
- Copy link: right-click a song, album, artist or playlist to copy its
  YouTube Music link (also `ctl link`).
- Artist pages: Subscribe button with the subscriber count, and a
  "⋮" menu (also on right-click) with Copy link and Don't recommend.
- Scrolling the Now Playing lyrics by hand shows a "Back to autoscroll"
  button that brings the lyrics back to the current line (#180).
- Sign in with Google: Settings > Account opens Google's sign-in page
  in its own window, then brings the app back. No cookie file (#167).
- `ctl sign-in` opens the same sign-in window.
- Signed-in sessions refresh their cookies in the background, like a
  browser tab, so you stay signed in longer.
- If Google ends your session, the app signs you out and says so
  instead of failing quietly.
- Dragging a song to the top or bottom edge of the queue or a playlist
  now scrolls the list, so long lists reorder without a scroll gesture.
- The queue panel stays open while you drag a song, even when it is
  not pinned and the cursor leaves it.
- Songs you play now land in your YouTube Music history, so
  recommendations and your recap include them (off in Settings > Sync).
- History shows your YouTube Music history while signed in, so plays
  from your phone or the website appear here too (#195).
- History's Today and Yesterday follow your local clock, not UTC, so
  they match YouTube Music's own history page (#195).
- Mini player: drag the progress ring around the cover to seek (#166).
- Paste a YouTube or YouTube Music link (or a video id) in search to see
  that song in the popup; Enter plays it, right-click opens its menu
  (45ee893).
- Album, artist and playlist links work too: Enter opens their page
  (45ee893).
- Artist handle links (`music.youtube.com/@name`) open the artist, and
  typing `@name` in search lists matching artists (45ee893).
- Pressing Enter while a pasted link is still loading now plays or opens
  it as soon as it loads (45ee893).
- Save as playlist button in the queue panel: keep a mix or radio as
  one of your playlists, with or without autoplay (`ctl save-queue`).
- Starting a mix or playing a playlist or album that is still loading
  shows a spinner where you clicked, and in the play button (#181).
- A loading mix shows placeholder rows in the queue's Autoplay list (#181).
- Search, album, artist and playlist pages show pulsing placeholders
  shaped like the content while it loads (#181).

### Changed

- Lyrics pick the richest provider by themselves (word-by-word timing
  first, then romanization, then synced lines), replacing the Default
  lyrics provider setting; the `< >` switcher still picks one by hand.
- macOS: the window has no title bar band anymore; the window buttons
  sit in the top-left corner and the header's empty space moves it.
- Volume is one button in the player bar: hover it for a vertical
  slider above the bar (wheel works too), click it to mute (#238).
- Search results are grouped by kind (songs, videos, albums, artists,
  playlists) under a bigger top result, each with a Show all button
  beside its title.
- Clearing the search box keeps the last results on the page until
  you search again.
- Song, album and artist info and Add to playlist close with an X in the
  top-right corner instead of a button at the bottom.
- Settings is now a dialog instead of a page: all settings in one
  scroll, the section list jumps to a section and the rest dim.
- Scrobbling accounts are set up right in Settings (no extra dialog);
  the volume slider lives only in the player bar now.
- Bigger cards on Home, search, artist pages and every other card grid,
  with room for longer titles.
- Menu buttons look the same everywhere: a "⋮" in a round outline on
  artist, album and playlist headers, and only on hover in song rows.
- Song, album, artist and playlist menus group their options (play,
  library, go to, manage) with dividers between the groups.
- The song menu no longer offers Remove from autoplay; the queue
  panel's remove button still does it.
- Unsynced lyrics now look like synced ones (same size, spacing and
  stanza gaps), just without a highlighted line or edge fade.
- Playlist covers show a grid of four album covers, like YouTube Music,
  once a playlist has songs from four different albums (#203).
- Artist pages open with a wide banner photo and the artist's name over
  it, in place of the round picture (#208).
- Artist pictures are round everywhere, like on YouTube Music (#190).
- Album and artist pages show their total length like playlists
  ("1 h 58 min") instead of minutes and seconds (#202).
- Opening the mini player now closes the main window (#199). The mini
  player's Open button brings it back.
- Closing the mini player puts the main window back without taking
  focus. Launching the app again also shows the main window.
- The mini player always opens centered on the main window, and it
  closes at once with no flash of the player bar.
- Artist pages: "Show more" is now "Show all", at the right end of
  the Popular heading, with a little more space around it (#194).
- Artist pages show YouTube Music's own song count and length in the
  header, and "Show all" usually opens instantly (#194).
- The player bar's blank space keeps the normal cursor; only its
  buttons and sliders show the pointing hand.
- Lyrics: the current line is closer in size to the lines around it,
  so line changes feel smoother, and verses are spaced further apart.
- Now Playing lyrics: the current line sits in the upper third (the
  last verse too), and the scrollbar is gone.
- Now Playing: a bigger cover with even 64px gaps at every window size,
  and lyrics left-aligned beside it; lines no longer light up on hover.
- The search popup's top results now mix artists, albums and playlists
  with songs, in the order YouTube Music ranks them (45ee893).
- Artist pages: "Show more" under Popular opens every top song on its
  own page (like a playlist), so the albums below no longer move (#183).
- Now Playing: bigger, bolder lyrics, and the cover art casts a drop
  shadow so it stands out from the page (#186).
- Clicking blank space in the player bar opens Now Playing (click
  again to close it), like YouTube Music (#186).
- Now Playing: the cover sits centered beside the lyrics, and verses
  fade toward the edges so new lines fade in as they scroll (#186).
- Now Playing grows with big windows: the cover, titles and lyrics
  scale up to fill the space instead of leaving wide margins (#186).
- Now Playing: the lyrics source and romaji buttons stay put at the
  top while the lyrics scroll under them (#186).
- The Settings "Cookie import" section is now "Account" and offers
  Sign in with Google (#167).
- The Flatpak build includes the Sign in with Google window (it now
  uses the GNOME runtime).
- A loading song keeps its title in the player bar and mini player;
  the play button spins until it starts (#181).
- Drag the mini player from any empty spot on the pill, not just the
  cover and title (#171).
- Now Playing shows the art beside the lyrics on any window wide and
  tall enough for both, not only on very wide ones (#170).
- Songs start much faster: the audio stream is now found with one quick
  request, with yt-dlp kept as the fallback.
- The next song is prepared a few seconds into the current one, so
  skipping ahead starts at once.
- Premium accounts: 256 kbps songs also start much faster (about a
  second instead of several); needs Deno or Node installed.

### Fixed

- The Now Playing menu, account menu and playlist sort menu now cast a
  drop shadow, like the other menus (#239).
- Clicking blank space inside a menu or dialog no longer closes it (#222).
- Song menus no longer offer Play now for the song already playing (#222).
- Full screen Now Playing hides the player bar while you drag a song (#222).
- Dragging a song in the queue or a playlist is steadier: rows no
  longer shift under the cursor and the drop spot follows it (#222).
- Player bar on narrow windows: the song title and artist stay on one
  line (cut with "…") instead of breaking letter by letter (#238).
- The search top result matches YouTube Music's again when its card
  arrives in another layout or language (it could show another song).
- Searches whose words span a song's title and artist show every
  result again instead of a lone top result.
- Typing a search slowly no longer saves half-typed words to your
  search history: the search waits a little longer after you stop typing.
- Playing a music video now shows the Song / Video switch on Now Playing,
  so you can watch the video itself.
- Playing a song from an album page queues the whole album: earlier
  songs sit behind it, so Previous reaches them (#231).
- Clear queue keeps the song that is playing and removes only the rest;
  the Save as playlist button beside it is now a circle (#229).
- Long translations no longer break buttons in two: the update and
  playlist dialogs keep each label on one line in every language.
- Open or Close in the mini player now brings the main window back out
  of full screen, not with a full-screen layout stuck in a window.
- Romaji reads 何 as "nani" where it is sung that way and keeps the
  doubled sound of っ ("shimattari", not "shima tari").
- Dialogs no longer drop their text field focus or scroll position as
  they finish opening.
- Lower memory use: with romaji on, the Japanese dictionary is only
  open while new lyrics are romanized (up to ~115 MB less).
- Lower memory use with Japanese or styled song titles: missing
  characters no longer open hundreds of system fonts (Linux).
- Linux: the app no longer loads the OpenGL driver next to Vulkan.
- Linux: much lower memory on systems with transparent huge pages
  on (CachyOS, Fedora): the app opts out of them.
- Smaller playback buffer and fewer background threads.
- Music videos free their memory 20 seconds after Now Playing, picture
  in picture and full screen are all closed.
- A song's music video loads the first time you pick Video, instead of
  in the background; switching back to it after that stays instant.
- Menus opened near the bottom of the window open upward or shift to
  fit, so their last items are never cut off or scrolled away.
- Reordering a playlist that has the same song twice now sticks and
  reaches YouTube Music, instead of being undone.
- Newest first and Oldest first place each copy of a repeated song by
  its own add date, like YouTube Music.
- A song that appears twice in a playlist now highlights only the row
  under the cursor, and removing it removes just that copy.
- Fullscreen Now Playing: the "Back to autoscroll" button sits above
  the player bar's reveal zone, so it can be clicked again.
- The "Back to autoscroll" button lines up with left-aligned lyrics
  instead of floating in the middle of the empty column.
- Fullscreen Now Playing fills the screen edge to edge, with no margin
  showing the background around it.
- Now Playing lyrics scroll the first verses down to the reading line
  instead of leaving them dimmed at the top edge.
- Home: Recap and other "Made for you" playlists open with their songs
  and show their cover art (#190).
- Playlist and album pages no longer stay empty after browsing for a
  while: the app stops reconnecting to YouTube Music on every page (#202).
- Fewer "unusual traffic" blocks from YouTube: the app remembers its
  YouTube Music visitor identity across restarts and keeps working on it
  during a block (#178).
- When YouTube rate-limits your network, the error now says so and
  suggests trying again in a few minutes (#178).
- Deleting a playlist also drops its unsent changes, and a list you had
  stopped syncing comes back from YouTube Music (#146).
- Sync no longer signs you out when YouTube Music can't be reached (#146).
- Changes waiting to sync no longer fail all at once, and a fresh
  sign-in drops old ones instead of replaying them (#146).
- Removing a song that's already gone from a YouTube Music playlist no
  longer fails on every sync (#146).
- "Go to artist" from a song now opens the same artist page as search:
  the artist's own name and photo, and correct song and album counts (#197).
- Artist pages no longer flash an album cover before the artist's photo
  loads: the photo slot waits for the real picture (#197).
- Playlists sorted Newest first or Oldest first now use the date each
  song was added on YouTube Music, so the order matches the website.
- A playlist's Manual order now matches YouTube Music, even when the
  playlist has another sort saved on the website.
- Reordering one of your YouTube Music playlists by drag now saves the
  new order to YouTube Music too.
- Artist "Show all" now lists every song of the artist's top songs,
  not just the first 100 (#194).
- Songs over an hour long show their length as `1:02:26`, not `62:26` (#195).
- One of your playlists opened from search or a pasted link now shows
  its full page (rename, delete, sort, search) like the sidebar (#185).
- Other people's playlists show their length in hours and minutes
  (like "4 h 53 min") instead of a long minute count (#185).
- Album and artist menus show every option at once; picking one before
  its songs load waits for them instead of the option appearing late.
- Library albums tagged with a reissue's plain title (e.g. "Hybrid
  Theory") now find their YouTube Music album.
- Library EPs (e.g. "yaxzerothree") now find their YouTube Music
  album; a library album is looked up once, then its link is instant.
- Album Copy link and album pages open instantly for songs seen in
  search, home, artist pages or playlists: no lookup by title first.
- Dialogs keep a margin from the window edges on small windows instead
  of touching the frame (#179).
- macOS: closing the mini player no longer brings the main window to
  the front (#171).
- Play next on a song already in the queue moves it up instead of
  adding a second copy.
- The queue's remove button removes the exact row you clicked, even
  when the same song is queued twice.
- Mini player lyrics no longer jump while you follow them: a verse keeps
  the same line breaks before, while and after it is highlighted.
- Mini player: long verses no longer hide the lines around them; the
  previous and next verses peek in, fading toward the edges.
- Side panels opened by hovering now close when the pointer leaves the
  window or you switch to another app (#172).
- Opening a page now starts at the top instead of keeping the last
  page's scroll; Back and Forward return to where you left each page
  (#177).

### Removed

- Importing a cookies.txt file: Sign in with Google replaces it.

## 0.3.0 - 2026-12-09

### Added

- Cast to speakers (experimental): play on Chromecast, Google Nest,
  Google TV, Sonos, smart TVs and other DLNA speakers (#155).
- Themes: pick Dark, Light, Catppuccin, Nord, Rose Pine, Tokyo Night
  or Gruvbox in Settings > Appearance.
- Follow system: switch between a light and a dark theme with your OS.
- Your own themes: import a .toml or .json file, or drop it in the
  themes folder (see docs/THEMES.md).
- Optional accent color taken from the playing song's album art.
- Every theme keeps text, knobs and the logo readable: colors that are
  too faint are adjusted, and backdrops dim more behind bright covers.
- `ctl theme` commands to list, pick and reload themes.
- Winamp skins: import a classic .wsz skin as a theme; the whole app
  takes its colors.
- With a Winamp skin theme, the mini player becomes the skin's classic
  window, with its equalizer and playlist windows.
- Resize the Winamp skin mini player by dragging its bottom-right corner.
- EQ preamp: boost or cut everything before the bands (Settings EQ,
  the Winamp skin equalizer, `ctl eq preamp`).
- Winamp skin sliders show what they set in the title area while held.
- Winamp skin players show a live spectrum analyzer, like Winamp's,
  in the full window and the collapsed strip.
- Themes can now change more than colors: corner shapes, outlines,
  shadows, spacing and the font (see docs/THEMES.md).
- Themes can set a background picture and replace the app's icons.
- Themes can move the player bar to the top, swap the library and
  queue panels, and choose which controls the player bar shows.
- Player bar controls a theme can add: Stop, Queue and Song radio.
- New built-in theme, Studio: square corners, player bar on top.
- A step-by-step guide to making your own theme
  (docs/CREATING_A_THEME.md).
- Themes can color the player bar and its play button on their own,
  put the seek bar across the top of the player bar, and drop every
  gap between panels.
- Volume leveling (Settings > Playback): songs play at a similar
  loudness, so quiet tracks no longer need a volume bump (#124).
- Artist pages show every YouTube Music shelf: albums, singles & EPs,
  videos, live performances, featured on, playlists and similar artists
  (#149).
- "More" on an artist's albums or singles opens their full discography
  (#149).
- Signed-in artist pages show your own "Fans might also like" picks,
  like YouTube Music does (#149).

### Changed

- Playing a song from a playlist now queues the whole playlist and
  starts at that song, so the earlier songs stay a Prev away (#147).
- Expanding the queue panel scrolls to the playing song in the second
  row, like the collapsed rail, instead of the last scroll position
  (#156).

### Fixed

- Opening a link from Settings no longer freezes the app until the
  browser closes (when the browser was not already running).
- Pausing or stopping while a song is still loading now sticks: the
  song no longer starts playing once it finishes loading (#152).
- Mouse back/forward buttons now navigate pages even when the mouse
  sends them as Browser Back/Forward keys; Alt+Left/Right (Cmd+[ / ] on
  macOS) work too.
- macOS: mouse back/forward buttons set up as page swipes (Logi Options+,
  Mac Mouse Fix, SteerMouse) now navigate pages.
- Dropdown lists (fonts, language, sort) no longer lose their bottom
  items when they open over the player bar.
- macOS: dragging the mini player while another window has focus no
  longer snaps its corner to the cursor (#158).
- The queue shows "Playing from" for every source (playlists, albums,
  artists, home cards, song radio), not only started mixes (#151).
- Covers no longer go missing on pages with many cards in view, and
  playlist covers hosted on ggpht.com now load (#149).
- Now Playing lyrics no longer bounce when following the first verses
  at the top of the list (#144).
- Highlighted lyrics no longer reflow word by word while they scroll in;
  each verse keeps its line breaks (Now Playing and mini player) (#145).
- Artist and album pages no longer lose their photo or albums when you
  search for something else, and show the newest data a search finds (#148).
- Home album cards now play, shuffle or queue the whole album, not just
  the songs already in your library.
- Play on a Home album card replaces the queue instead of adding to it.

## 0.2.2 - 2026-11-24

### Added

- YouTube Premium accounts signed in with cookies now stream in 256 kbps
  AAC; other accounts keep the standard 128 kbps (#133).
- Romaji under Japanese lyrics, so you can sing along without reading
  Japanese, also in the mini player: turn it on in Settings or with
  the button by the lyrics (#139).
- The first time romaji is turned on, a Japanese dictionary is
  downloaded once (about 46 MB) (#139).
- Album pages get a more button with Play, Shuffle, Add to queue, Add
  to playlist, Start mix and Go to artist.
- Right-click any album card, or the album shown as top search result,
  for the same album menu, including Add the whole album to a playlist.

### Changed

- Uses noticeably less memory (about a fifth less in a typical
  session) and no longer creeps up the longer it runs.
- Less CPU and network work on the Home page and library panel:
  connections and recommendations are reused instead of rebuilt.
- Album pages list songs like YouTube Music: track number, title,
  plays and length, without a cover or artist on every row.

### Fixed

- The `/` key focuses the search bar again and keeps you on the
  current page instead of switching to Search.
- The queue panel keeps its scroll position when it collapses and
  expands again, instead of jumping back to the top.
- macOS: text on non-Retina screens is drawn slightly heavier, so small
  and grey text is no longer thin and blurry.
- Importing or syncing a YouTube Music playlist with more than 100 songs
  no longer stops at the first 100.
- A brief network hiccup during sync no longer cuts a playlist short:
  the page is retried, and the saved copy is kept if it still fails.
- An imported YouTube Music playlist keeps its original name when you
  leave the name empty, instead of "Imported playlist".
- Songs that showed no length (some search results, artist top songs
  and playlist rows) now show it without having to play them first.
- Imported YouTube Music playlists swap music videos for their song
  versions again, including more loosely titled uploads.
- Songs from imported or synced YouTube Music playlists show their real
  album and duration (the album showed the song length).
- Album songs no longer lose their play counts after playing them.
- Album songs that also have a music video show the album cover, in the
  queue and the player too, instead of a video frame.

## 0.2.1 - 2026-11-17

### Changed

- The mini player opens in the middle of the main window the first
  time; after that it reopens where you left it.

### Fixed

- Hyprland: the mini player no longer shows a window border or shadow
  around the pill; no window rule is needed for that anymore.

## 0.2.0 - 2026-11-17

### Added

- Mini player: a small floating window with the current song, playback
  controls and a progress ring, tinted with the cover's colors.
- The mini player's lyrics button grows it into a five-line synced
  lyrics ticker; it remembers whether lyrics were open.
- The mini player reopens where you left it and its lyrics grow
  downward only (X11, macOS, Windows, Hyprland).
- The mini player always shows the current lyric line in full: long
  lines get smaller text and fewer surrounding lines instead of a cut.
- Synced lyrics in the mini player roll to the next line like a wheel
  picker instead of jumping (off with animations disabled).
- Now Playing and the Lyrics page show lyrics in the mini player's
  style (slightly larger): centered, current line bold, the rest fading.
- Hovering a lyric line shows a faint frosted highlight instead of a
  solid gray box.
- Unsynced lyrics in the mini player show in full, wrapped, and scroll.
- The mini player has its own window id (`yutu-mux-mini`); the README
  has a Hyprland rule that removes the frame around it.
- The player bar's mini player button also closes it when it is open.
- The mini player's Open button brings the main window forward on
  Hyprland too.
- The mini player's cover is sharp on high-resolution screens.
- macOS: opening or closing the mini player's lyrics no longer flickers
  with stretched content.
- Windows: the mini player no longer sits on a black box; it is a
  rounded panel, with Open and Close in place of the title on hover.
- `yutu-mux ctl mini` opens, closes and screenshots the mini player.
- Scriptable control: start with `--control` and drive the running app
  (play, search, navigate, screenshots) via `yutu-mux ctl`.
- `yutu-mux ctl quit` closes the app, and `ctl float` toggles tiling
  on Hyprland so `ctl resize` works there.
- Favorites has its own cover: a heart on a color gradient picked once
  for your library, with a matching glow on its page.
- In-app updates with Update and restart, Omit this version, or Update
  later (#97).
- Rename playlists from the right-click menu, synced while signed in (#96).
- Windows media keys and media flyout support (#99).
- The computer no longer goes to sleep while music is playing; the
  screen can still turn off (#104).
- Search inside a playlist; clicking a result still plays the whole
  playlist from that song on (#105).
- The top search bar and playlist search start compact and grow when
  you click into them (#105).
- Narrow windows (under 800px) open the library and queue as drawers
  from new header buttons; Settings moves into the library drawer (#107).
- New playlist dialog: set title, description and visibility (public,
  unlisted, private) when creating a playlist.
- Import a YouTube Music playlist from its link into a new playlist.
- Playlist imports use the song version of music videos when one exists.
- Import playlists from Spotify, Apple Music and Deezer links, or from a
  CSV export; songs not found on YouTube Music are listed at the end.
- Imports skip repeated songs and match titles regardless of accents.
- Right-click any text field to cut, copy, paste or select all.
- Export any playlist to a CSV file from its menu; the file imports back
  into Yutu Mux or other services.
- Sort Favorites by newest, oldest, title, artist or album, or drag
  songs into your own order (Manual).

### Changed

- On launch the restored song starts from 0:00 instead of where you
  left off (queue and current song are still restored).
- On narrow windows the playlist menu button sits on its own line, so
  the playlist search keeps its full width.
- The library's New playlist button now sits at the top of the
  playlists; the playlist filter box was removed.

- Clicking a recommended album on Home opens its album page instead of
  playing it right away (#112).
- Clicking a playlist in search results opens a playlist page with its
  songs instead of playing it right away (#112).
- The collapsed library rail now shows the app logo at the top.
- The player on narrow windows is more compact: one-line title, and the
  volume sits next to the playback buttons (#109).
- The History search matches the playlist search: a compact pill that
  grows while you type (#109).
- Now Playing toggle uses a microphone icon that fills while open.
- Start mix plays YouTube Music's own mix in the queue, labeled
  "Playing from" (#100).
- Autoplay uses the same YouTube Music mix and plays all of it (#100).
- Radio buttons are now Start mix, matching the Play/Shuffle size (#100).
- The Search tab and the / key focus the top search bar and select its
  text, so typing replaces the old query (#106).
- Medium windows (800 to 1100px) show the library and queue as slim
  rails that expand over the content on hover (#107).
- The back and forward arrows hide when the window is too narrow (#107).
- The window can no longer be shrunk below 360 x 480 (#107).
- On narrow windows, song titles end in "…", quick picks use one column,
  and album and artist headers stack the cover above the title (#108).
- Playlist, album and artist buttons wrap onto a second line instead of
  being cut off on narrow windows (#108).
- Song rows hide the heart button on narrow windows; Add to favorites
  stays in the right-click menu (#108).
- Very wide windows use more of the screen, and Now Playing shows the
  cover beside the lyrics (#108).
- Now Playing shows a soft blur of the cover's colors behind it, and
  playlist, album and artist pages glow with their cover at the top (#108).
- All text fields, search bars and pickers share one rounded style (#108).
- Play buttons are one round red button everywhere; Shuffle and Start
  mix are matching grey pills with icons, and all pills share one height (#108).
- Icon buttons get a round hover, and Settings uses switches instead of
  checkboxes (#108).
- Playlist pages get a new header: cover, bold title, song count and
  total length, a round play button, and Shuffle and search as pills;
  sorting moves above the song list (#108).

### Fixed

- macOS: the app runs on macOS 15 and newer.
- Now Playing lyrics keep following the current line to the end of
  the song instead of stopping on their own near the last verses.
- Now Playing lyrics scroll to the next line in one smooth motion
  instead of overshooting and settling back.
- The lyrics scrollbar no longer flashes on every automatic scroll;
  it shows only when you scroll yourself.
- Lyrics opened for a song that is not playing no longer highlight
  verses using the playing song's time.
- The playlist menu button no longer wraps under the search box on
  medium-width windows.
- Clicking an empty spot inside a dialog no longer closes it.
- The volume slider keeps its normal size on wide windows instead of
  stretching across the player bar (#113).
- Lyrics auto-scroll keeps the highlighted verse centered in short or
  narrow windows, even when lines wrap (#114).
- Albums with the same name by different artists (like two "Greatest
  Hits") no longer open each other's page or mix their songs (#112).
- An album page now shows the same cover as its card, instead of a
  music video frame (#112).
- Icon buttons (repeat, mute, like, panel pins) hover with a round
  highlight like the other player buttons; the narrow-window menu
  and queue buttons now show a hover too.
- Narrow windows no longer dim and stop responding to clicks when no
  drawer is open (#109).
- The Now Playing button in the player no longer shrinks on tight
  windows; the volume slider gets shorter instead (#109).
- On very small windows the library drawer scrolls again, search top
  results stack, and song rows keep room for the title (#109).
- The dimmed area behind a narrow-window drawer has rounded corners like
  the panels around it (#109).
- Hovering a song shown in several lists highlights only that row (#98).
- The library playlist list scrolls when it is longer than the window (#108).
- On narrow windows the volume slider lines up with the seek bar (#108).
- Typing in the search bar no longer freezes the app (#102).
- Search waits until you pause typing for 300ms (#102).
- Songs no longer show a 0:00 length in playlists, history, and search (#103).
- Videos without a known length learn it the first time they play (#103).

### Removed

- The Recent tab in the queue sidebar; use the History page instead.

## 0.1.0

- yutu-mux released for Windows, Linux, and macOS.
