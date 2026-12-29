# Downloads

Songs, playlists and albums saved on this device. Read before changing
this area. Code: `yutu_core::downloads` (rows),
`crates/yutu-ui/src/downloads.rs` (everything else).

- **Files** (`download_files.rs`): `Favorites/`, one folder per
  playlist and per album (`Artist - Album`), `Songs/` for songs saved by
  themselves, `Videos/`. Names are `Artist - Title`, with the track id
  added when that name is taken. A song in several lists is one file
  under each folder (hard links); a disk without them keeps it in the
  first folder only. Renaming a list renames its folder. New files wait
  in `.incoming/`, emptied at launch.
- **The user's own files** may sit in the same folder: only paths in the
  database are ever renamed or deleted. No sweep of unknown files.
- **The folder** (`downloads_dir` pref, default `downloads/` beside
  `library.db`; another database name gets its own) moves with every
  file, across disks too, all or nothing (`move_all`). It waits for
  songs on their way; nothing is fetched or deleted meanwhile.
- **Unplugged disk**: a picked folder that is not there forgets nothing
  and downloads nothing; songs stream until it is back.
- **Covers** stay in `downloads/art` in the data folder.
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
  not prefetched or preloaded, so karaoke separates it only when it starts.
- **macOS Now Playing** gets the cover as a local file that opened
  (`cover_file_url`, `yutu_desktop::media::cover_for_os`), never its web
  address: souvlaki does not check the image, so a failed load (no
  connection) ended the app with an Objective-C exception.
- **Lyrics** of every provider are saved with the song (`lyrics_cache`)
  and never expire while it is saved.
- **Saved albums and public playlists** keep their track list, so they
  open without a connection.
- **Music videos** (`download_videos.rs`, off by default, `mpv` +
  `innertube`): after the songs, one at a time, at the quality picked
  under the switch (`download_video_quality` pref; until then the
  player's), which leaves saved videos as they are. Picture only: the song keeps its own audio, so the file is
  silent in other players. The clock offset is worked out while
  downloading and saved. Only an account knows the videos of songs; one
  without a video is asked once, and again when the switch turns on. The
  player uses the file unless a higher quality is picked.
- **Settings, Downloads** (`download_settings.rs`): folder, playlist and
  video switches, and a bar of songs, videos and lyrics with the free space
  of the folder's disk written under it (`free_space`, read when Settings opens and
  when downloads change). Clear all and Delete videos (which turns the
  switch off, or they would come back) are held down to act
  (`step_download_hold`, `HOLD_MS`): letting go, moving off or scrolling
  cancels, and a plain click shows how. Show all
  opens the list: playlists and albums, then the songs saved by
  themselves under one Songs row that opens too.
- **Downloads playlist** (`__downloaded`) is virtual, latest first,
  shown while something is saved and the Settings, Downloads switch
  (`downloaded_playlist` pref) is on. It can't be renamed, deleted,
  uploaded or added to; removing a row removes that download.
- **Header icon** (`saved_badge`): filled when all songs are here,
  outline with `done/total` while saving.
- `ctl download` (`folder`, `videos`, `clear`, `playlist`), `ctl state` (`downloads`), `ctl playlists` (`saved`).
