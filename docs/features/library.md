# Library, search and sync

History, imports, search, home feed, playlist sync, explicit songs, info dialogs. Read before changing this area.

## History

- **History follows YouTube** (`yutu_core::server_history`,
  `history_rows`): signed in, the History page shows the account's
  YouTube Music history (`FEmusic_history`, raw signed-in POST with
  the local `utcOffsetMinutes` + `timeZone` (`ClientClock`: without
  them YouTube buckets "Today" in its own zone), tolerant rows, one
  row per song), re-read on Tick every `SERVER_HISTORY_REFRESH_SECS`
  while the page is open (Sync now forces it), tied to `session_gen`.
  This app's plays since the fetch sit on top (deduped); days bucket
  on the local clock (`history_section_local`). Signed in before the
  first answer: a skeleton (`history_server_pending`), never the local
  log swapped out later; signed out or that fetch failed: the local
  log as before. The local log is kept.

## Imports

- **Link import prefers songs**: every music video row (OMV/UGC) of an
  imported playlist is swapped for its song version via one filtered
  song search (`song_match::best_song_match`, `SWAP_MIN_SCORE`); live,
  remix, cover etc. never replace a plain video, weak matches keep the
  video. The server create sends the resolved ids (batched), never a
  `sourcePlaylistId` copy (that would bring the videos back).
- **Foreign playlist imports** (`playlist_sources.rs`): one link field
  routes by host (`detect_source`). Deezer uses its public API; Spotify
  (embed page, max 100 rows) and Apple Music (page JSON) read the
  public page of a user-pasted link. CSV/text exports are
  the documented fallback when a page format breaks. Rows match via
  `song_match::resolve_foreign` (songs first, video fallback); misses
  and capped reads show in the dialog summary (release status lines
  hide info).

## Search

- **Search page** (`search.rs` `all_plan`, `views_search.rs`): chips
  are YouTube Music's own for the query (`SearchAll.chips`, kind read
  from each chip's `params`, server order, only kinds the app lists;
  fixed row on old caches). All tab: top result beside its songs
  (`SearchAll.top_tracks`, the card's own rows, topped up with song
  rows) from `SEARCH_SPLIT_MIN`, stacked below it; then one section per
  kind in the order the server ranked each kind's best hit, each with
  Show all. View and art slots (`search_all_art_slots`) read the same
  plan: change one, change both. The page glows with the top result.
  The answer for the query on screen shows whole (never narrowed);
  clearing the box keeps the last results until the next search.
- **Search history** (`yutu_core::raw_suggest`): suggestions are a raw
  `get_search_suggestions` as the session; history rows carry their
  `feedback` token, and the trash button sends it (account-side, never
  local-only). The empty box opens recent searches on focus gained or
  when the query is cleared while typing (signed in only); removed
  texts stay hidden this run (`history_removed`) until a failure.
  Signed-in searches are recorded in that history, so only the search
  box searches as the session: every search the app makes on its own
  (import matching, link and route resolving) goes
  through the anonymous `lookup_search_*`
  (`only_the_search_box_sends_session_searches`).

## Home feed

- **Home feed** (`yutu_core::raw_home`, `yutu-ui/src/home_feed.rs`):
  Home is YouTube Music's own `FEmusic_home` (raw browse as the
  session), shelves in server order, mood chips reload it with their
  params. Continuations need the first page's `visitorData` in the
  request context; up to `HOME_FEED_MAX_PAGES` follow by themselves.
  Fetched from Tick while Home shows (first sight, `HOME_FEED_TTL`,
  `session_gen` change); the plain feed is saved (`home_feed` pref)
  and paints at boot, also offline. Home has no local shelves: until a
  first feed lands it shows placeholder shelves, or a short message
  when the fetch fails or there is no connection. The Discovery page
  (Weekly Mix, Forgotten Favorites) opens with `ctl nav discovery`.
  A shelf's "More" (`HomeShelf::more`, only when the server sends the
  button) opens a playlist or an Explore-shaped page: "Listen again"
  and "Mixed for you" (`ExploreTarget::is_home_page`, signed in only)
  render as Explore pages but light Home in the sidebar. Unknown
  targets show no button.
  A fresh sign-in reloads it once the session is saved (the first
  import stage; a fetch between the window closing and then is still
  the signed-out feed), at once on Home, else on the next visit.

## Library page

- **Library page** (`library_page.rs`, `yutu_core::server_library`,
  `Route::Library`, `ctl nav library`): tabs Library and Downloads,
  chips Playlists / Songs / Albums / Artists (press the active one to
  clear it; no Artists on Downloads), sort Recent activity / A to Z /
  Z to A, with a round History button beside it. Favorites and
  Downloads always lead the playlists.
- Signed in, cards follow the account's recent activity and add its
  saved albums, artists and public playlists; signed out, albums and
  artists come from the favorites. The account's answer is cached
  (`library_feed` pref), read again after 10 minutes while the page
  shows, and a section that failed keeps its last answer. Signing out
  drops it.
- Profiles and Podcasts are left out: the app has no pages for them.
- Long lists show 100 at a time with Show more.

## Explore

- **Explore** (`yutu_core::raw_explore`, `yutu-ui/src/explore.rs`,
  sidebar button, `ctl nav explore[:<browse-id>[:<params>]]`): YouTube
  Music's `FEmusic_explore` and the pages its buttons open (New
  releases, Charts, Moods & genres, one mood). All are one route
  (`Route::Explore(ExploreTarget)`), one parser and one view: sections
  in server order, each holding links, cards, ranked songs or ranked
  artists, as a sideways strip or a wrapping grid. What the server
  sends decides what shows (some accounts get Top songs, others
  Trending). The country comes from the connection or the session: the
  server ignores the request's `gl`. The Charts country picker and
  podcasts are not shown. Pages are cached in memory per target and
  refetch after `HOME_FEED_TTL`, a session change or a language change;
  an empty answer counts as a failure. Mood colors come from the server
  (`argb_color`). Offline builds have no Explore button.

## Reload button

- **Reload** (`reload.rs`, header button after the nav arrows, same
  visibility, `ctl nav reload`): fetches the page on screen again,
  same route, no history entry, scroll kept. Server pages drop their
  cached answer for that route and rerun their open path; Home
  refetches the feed; Search reruns the typed query past the cache;
  History re-reads the account history; a synced playlist or
  Favorites runs a sync; device-only pages just repaint. While it
  loads the page shows its skeleton: dropped caches trigger the usual
  pending skeletons, pages that keep content (Home, Search, History,
  a syncing playlist) mark `reloading` until their fetch settles.
  The button itself turns into the spinner while the page on screen
  loads (`page_fetching`: first open or a reload).

## Sign-in library choice and sync

- **Sign-in library choice + playlist sync state**
  (`playlist_sync.rs`): Sign in with Google over a non-empty local
  library first opens the `ImportChoice` dialog (Keep my playlists /
  Start fresh / Cancel; `ctl sign-in keep|fresh` answers it). The pick
  opens the window and applies only once it signs in (cancel clears
  nothing). Both drop favorites, dislikes and every pending
  push (`reset_library`); Keep turns synced lists missing from the
  account into device-only copies instead of pruning them. An empty
  library still drops pending pushes, silently. Playlist headers show
  Synced / Uploading / Only on this device; the playlist menu uploads
  a local list or stops syncing a server one (`detach_to_local` +
  `unsynced_playlists` skip list, so it never returns as a twin;
  each record links its copy: deleting the copy drops the record and
  the list's pending pushes via `forget_playlist`, an upload relinks).
  Pending replay runs over one connection, sequentially (one login
  per row once overran the network), and a transient connect failure
  (`connect_error_is_transient`) never deletes the saved session.
  Server removes are idempotent (already gone = success).

## Explicit songs

- **Explicit songs** (`yutu-ui/src/explicit.rs`): `Track.explicit`
  comes from YouTube Music's `MUSIC_EXPLICIT_BADGE` (typed rows via
  `Explicit`, raw rows via `has_explicit_badge`, radio via the raw
  watch page) and is sticky once true (cache, catalog). Rows show the
  "E" label (`with_explicit_badge`); the Now Playing title and its
  sticky header put it after the last word
  (`title_with_explicit_badge`: the title is broken into lines at
  the real width by `wrap_words`, so the label rides the last line,
  centered on it). `hide_explicit` (off by
  default) filters browse lists, recommendations and bulk plays
  through `hides_track` / `drop_hidden`; history and the existing
  queue stay as they are, and hiding never edits a playlist.

## Info dialogs

- **Info dialogs + lyrics credits** (`yutu_core::raw_info`,
  `yutu-ui/src/info.rs`): song, album and artist menus end with an
  info entry (`InfoMsg::Open`, `ctl info`) opening one modal dialog.
  Song credits are YouTube Music's own (`MPTC<videoId>` browse,
  anonymous, roles worded by the server in the UI language), fetched
  once per song alongside its lyrics (`start_lyrics_fetch`) and shown
  as a footnote after the last lyric row in `lyrics_content_in` (after
  every row, so follow geometry never moves; not in the mini ticker).
  Album notes are a raw browse of the album id; the artist About rides
  the artist page parse (`ArtistPage.about`). `info_sync` (after every
  update) starts a read once an album browse id or artist channel
  lands. Wikipedia prose keeps its CC-BY-SA source line as a link.
