# Downloads

Songs, playlists and albums saved on this device. Read before changing
this area. Code: `yutu_core::downloads` (rows),
`crates/yutu-ui/src/downloads.rs` (everything else).

- **Files** live in `downloads/` beside `library.db` (another database
  name gets its own folder): `audio/<id>.<m4a|webm>` and `art/`. Only
  bytes that look like audio are kept, written to a temporary file
  first. Unknown files in `audio/` are deleted at launch.
- **What is wanted**: a song downloaded by itself, or listed by a saved
  collection (playlist, album, public playlist). One reconcile step
  downloads what is missing, two at a time, and deletes what nobody
  wants. Unfinished work resumes at the next launch; a failed song
  retries after 30 s, 2 min, 15 min, then hourly.
- **Saved playlists follow their list**: added songs download, removed
  ones are deleted. Never to an empty list: a failed sync must not wipe
  files. A local list that gets its server id is repointed.
- **Removing** a song that a saved playlist still lists is refused, with
  a status line naming the playlist.
- **Playback**: the saved file comes first, before any resolve, and a
  missing or broken file falls back to streaming. A saved next song is
  not prefetched, so karaoke separates it only when it starts.
- **Lyrics** of every provider are saved with the song (`lyrics_cache`)
  and never expire while it is saved.
- **Saved albums and public playlists** keep their track list, so they
  open without a connection.
- **Downloaded** (`__downloaded`) is a virtual playlist, latest first,
  shown while something is saved and the Settings, Playback switch
  (`downloaded_playlist` pref) is on. It can't be renamed, deleted,
  uploaded or added to; removing a row removes that download.
- **Header icon** (`saved_badge`): filled when all songs are here,
  outline with `done/total` while saving.
- `ctl download`, `ctl state` (`downloads`), `ctl playlists` (`saved`).
