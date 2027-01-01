# Control socket (`yutu-mux ctl`)

Drive the **running** app from a terminal, a script, or an AI agent
with semantic commands instead of synthesized clicks. Every command
goes through the same `Message` the UI sends, so the app behaves
exactly as if a person clicked (same-song no-op, queue replacement,
seek holds all apply).

## Enable it

The listener is opt-in. Start the app with either:

```sh
yutu-mux --control
YUTU_CONTROL=1 yutu-mux        # or: YUTU_CONTROL=1 cargo run
```

It listens on a Unix socket, owner-only (`0600`) inside a private
(`0700`) directory:

- `$XDG_RUNTIME_DIR/yutu-mux/control.sock` (Linux), else
- `$TMPDIR/yutu-mux-$USER/control.sock` (macOS / no runtime dir).

`YUTU_CONTROL_SOCKET=/path/to.sock` overrides both (app and client).
There is no TCP listener and no Windows support.

## Use it

```sh
yutu-mux ctl ping
yutu-mux ctl state                       # route, now playing, position, window
yutu-mux ctl --wait search daft punk     # waits, then prints the results
yutu-mux ctl search-filter videos        # pick a filter chip (all|songs|videos|albums|artists|playlists|featured)
yutu-mux ctl play-result 0
yutu-mux ctl seek 60
yutu-mux ctl settings appearance         # Settings dialog on a section (bare: last one)
yutu-mux ctl settings search theme       # Settings filtered by a search
yutu-mux ctl settings close
yutu-mux ctl keys                        # shortcuts: actions, keys, defaults
yutu-mux ctl keys set next ctrl+j f9     # rebind (up to 2 keys, or `none`)
yutu-mux ctl keys reset [next]           # defaults for one action, or all
yutu-mux ctl keys press mute             # run an action like its key
yutu-mux ctl keys record next 1          # Settings listens for slot 1's keys
yutu-mux ctl keys hints on               # shortcut keycaps on the controls (like holding Alt)
yutu-mux ctl account-menu                # the header's account menu (on|off)
yutu-mux ctl resize 900 700
yutu-mux ctl screenshot shot.png         # captures the real (main) window
yutu-mux ctl mini open                   # mini player: open|close|restore
yutu-mux ctl show                        # main window back (the mini player closes it)
yutu-mux ctl mini lyrics on              # its lyrics ticker
yutu-mux ctl mini screenshot mini.png    # captures the mini window
yutu-mux ctl video                       # Now Playing: switch song / music video
yutu-mux ctl video fullscreen on         # music video full screen (on|off)
yutu-mux ctl video pip on                # music video picture in picture (on|off)
yutu-mux ctl video quality 1080          # music video quality (1080|720|480|360)
yutu-mux ctl lyrics romaji on            # romaji under Japanese lyrics
yutu-mux ctl lyrics translate on         # translation under each lyric line
yutu-mux ctl lyrics translate-lang ja    # translate into Japanese (this run; `default` = Settings)
yutu-mux ctl lyrics follow               # back to autoscroll after a manual scroll
yutu-mux ctl lyrics size bigger          # lyrics text size (bigger|smaller|reset)
yutu-mux ctl np-tab related              # Now Playing tab (up-next|lyrics|comments|related)
yutu-mux ctl strip next 2                # scroll the third shelf on screen by a page (next|prev)
yutu-mux ctl report-plays on             # add plays to the YouTube Music history
yutu-mux ctl sync-queue on               # keep the queue in sync with YouTube Music
yutu-mux ctl sync-queue continue         # continue the other device's queue when asked (dismiss: not now)
yutu-mux ctl scrobble on                 # scrobble to ListenBrainz
yutu-mux ctl home reload                 # fetch the YouTube Music home again
yutu-mux ctl nav explore                 # YouTube Music's Explore page
yutu-mux ctl nav explore:FEmusic_charts  # New releases (FEmusic_new_releases), Charts, Moods & genres (FEmusic_moods_and_genres)
yutu-mux ctl nav reload                  # fetch the page on screen again (header reload button)
yutu-mux ctl home chip relax             # pick a home mood chip (off: plain feed)
yutu-mux ctl hide-explicit on            # hide songs marked explicit (E)
yutu-mux ctl nav library                 # the Library page
yutu-mux ctl download                    # save the song playing (or a song id)
yutu-mux ctl download playlist:PLabc     # save a playlist (album:<id> too)
yutu-mux ctl download remove playlist:PLabc   # remove a download (same ids)
yutu-mux ctl download playlist off       # hide the Downloads playlist
yutu-mux ctl download videos on          # save music videos too
yutu-mux ctl download quality 720        # quality videos are saved at (1080|720|480|360)
yutu-mux ctl download folder /mnt/music  # change the folder (bare: open it, `default`: back)
yutu-mux ctl download clear videos       # remove all videos (`all`: every download)
yutu-mux ctl discord on                  # show the song on your Discord profile
yutu-mux ctl log-volume on               # logarithmic volume slider
yutu-mux ctl state | jq .offline         # true while there is no internet connection
yutu-mux ctl karaoke on                  # lower the vocals (mpv only; state: `ctl state` karaoke.state)
yutu-mux ctl karaoke vocals 0.2          # karaoke vocals level (0 = lowest, 1 = as mixed)
yutu-mux ctl karaoke cpu on              # run karaoke on the CPU (off: the GPU first)
yutu-mux ctl karaoke lead on             # lower only the lead vocal (off: all vocals)
yutu-mux ctl autoplay off                # no related songs after the queue
yutu-mux ctl to-autoplay dQw4w9WgXcQ     # move a queued song to the top of autoplay
yutu-mux ctl theme                       # themes, picks, failures
yutu-mux ctl theme set nord              # a theme id, or `system`
yutu-mux ctl theme reload                # re-read the themes folder
yutu-mux ctl theme import ~/skin.css     # import a theme file (.toml .json .wsz .css .rics)
yutu-mux ctl theme store                 # Better Lyrics themes (the first call loads the list)
yutu-mux ctl theme store <id>            # import and apply one of them
yutu-mux ctl theme skins zelda           # search the Winamp Skin Museum (call again for the answer)
yutu-mux ctl theme skin <id>             # import and apply one of them
yutu-mux ctl theme art on                # accent color from album art
yutu-mux ctl theme size 2                # Winamp skin mini player scale (1 to 4)
yutu-mux ctl theme backdrop mica         # Windows 11 backdrop (off|mica|mica-alt|acrylic)
yutu-mux ctl eq preamp 3                 # EQ preamp in dB (-12 to 12)
yutu-mux ctl cast scan --wait            # look for speakers (then `ctl cast` lists them)
yutu-mux ctl cast "Living Room" --wait   # play on a speaker; `cast off` returns here
yutu-mux ctl --wait recognize            # listen to this computer, search the song
yutu-mux ctl recognize mic               # listen through the microphone instead
yutu-mux ctl info                        # song info + credits of the song playing
yutu-mux ctl info artist UCiMhD4jzUqG-IgPzUmmytRQ   # artist info (album <id> too)
yutu-mux ctl info show                   # what the open info dialog loaded
yutu-mux ctl save-to                     # Add to playlist dialog for the song playing
yutu-mux ctl save-to add "Night chill"   # add it to a playlist (id or title; remove too)
yutu-mux ctl save-to new "Gym mix"       # new playlist already holding it
yutu-mux ctl save-to show                # the dialog's playlists and what is saved
yutu-mux ctl save-to playlist PLabc      # Add to playlist dialog for a playlist's songs
yutu-mux ctl queue-playlist PLabc next   # a playlist's songs after the song playing
yutu-mux ctl sign-in                     # open the Sign in with Google window
yutu-mux ctl search-history              # recent searches under the empty box
yutu-mux ctl search-history remove queen # remove a search from your history
yutu-mux ctl sign-in keep                # same, keeping this device's playlists
yutu-mux ctl save-queue "Road trip"      # save the queue as a playlist
yutu-mux ctl playlists                   # ids, titles, sync state
yutu-mux ctl playlist-sync u3 upload     # device-only list to YouTube Music
yutu-mux ctl playlist-sync PLabc stop    # stop syncing (keeps a local copy)
yutu-mux ctl help                        # full command list
```

Output is JSON on stdout; errors go to stderr. Exit codes: `0` ok,
`1` the app refused or is unreachable, `2` usage error.

`quit` saves the session (queue, position, EQ) and closes the app.

### Hyprland

Tiled windows ignore resize requests, so under Hyprland:

```sh
yutu-mux ctl float on      # float the app window (like a Super+T bind)
yutu-mux ctl resize 900 700
yutu-mux ctl float off     # back to tiled (also: `ctl tile`)
yutu-mux ctl float         # toggle
```

`float` and `resize` go through `hyprctl`, targeting the app's own
main window, never the focused one and never the mini player. `resize` on a tiled
window fails with a hint instead of silently doing nothing. Other
tiling compositors (Sway, niri) may still ignore `resize`;
`state.window` always reports the real size.

`--wait` polls `state` until `busy` is false (search, track loading,
artist/album pages) and then prints the search results (after
`search`) or the state (anything else). `--timeout <secs>` bounds it
(default 20).

## Remote sessions

The socket is local. To drive the app on your desktop from another
machine, forward the socket over SSH and point the client at it:

```sh
ssh -L /tmp/yutu.sock:/run/user/1000/yutu-mux/control.sock desktop
YUTU_CONTROL_SOCKET=/tmp/yutu.sock yutu-mux ctl state
```

Screenshot paths are written **on the machine running the app**.

## Wire format

One JSON object per line each way, so any client works:

```sh
echo '{"args":["state"]}' | socat - UNIX-CONNECT:$XDG_RUNTIME_DIR/yutu-mux/control.sock
# {"ok":true,"data":{...}}   or   {"ok":false,"error":"..."}
```

`args` are the same words the CLI takes. A connection may send many
requests; each gets one reply line in order.
