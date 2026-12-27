# Mini player

The second, always-on-top pill window. Read before changing this area.

## Mini player

- **Mini player** (`mini_player.rs`, design "Pill · Glow"): the app is
  an `iced::daemon`; the main window opens at boot and closing it
  quits (`Message::WindowClosed`). The mini player is a second
  frameless, transparent, always-on-top window that stands in for
  the main one: opening it **closes** the main window
  (`close_main_for_mini`, `main_closed`; never minimize or hide:
  Wayland can do neither), all app state stays. Windows only
  (`MiniPlatform::hides_main`, `main_hidden`): the main window is
  hidden instead (off screen and taskbar, Win32 `ShowWindow` in
  `yutu_desktop::windows_window`), since a reopened window always
  comes up in front there; Close shows it minimized and unfocused,
  Open shows and focuses it. Open
  (`restore_from_mini`) closes the mini and reopens the main window
  (same size, maximized state, position where clients may place
  windows); the mini's Close (`close_mini_behind`, also a mini
  closed from outside) reopens it unfocused (macOS yields
  activation first), so the app is never windowless (a Dock click
  could not bring it back). `ShowMainWindow` shows it too: a second launch
  (`yutu_core::activation`, always-on Unix socket keyed by data
  dir, the new process exits; debug builds skip it on both ends so
  `cargo run` starts beside an installed app, `YUTU_SINGLE_INSTANCE=1`
  re-enables it), MPRIS `Raise`, `ctl show`. Window
  events are filtered to `main_window` (`event_window`: none while
  it is closed), so the mini window never moves the app's cursor,
  layout mode or drag arming. Views/titles/themes go
  through `view_for` / `title_for` / `theme_for`; `view()` stays the
  main window. Lyrics toggle resizes downward, kept in `mini_lyrics`.
  The progress ring seeks (press/drag on the ring band, `ring_hit`;
  the art inside still drags the window) via `SeekPreview`/`SeekRelease`.
  Own app id `yutu-mux-mini` (README has the Hyprland rule). Every
  open centers it on the main window (`mini_open_position` on
  X11/macOS/Windows, `hyprctl` under Hyprland before the main window
  closes; never a saved spot), top edge re-pinned after a lyrics
  resize since Hyprland keeps centers. Close is instant (no
  `hyprctl` read first) and the closing window draws nothing
  (`mini_closing`), never the main view.
  Hyprland dispatchers address windows by `address:`, never `pid:`
  (two windows). Platform workarounds are gated on `MiniPlatform`
  (detected at open: Hyprland, Wayland, X11, MacOs, Windows), never
  applied everywhere; macOS/Windows get their own fixes when needed,
  and tests set the platform explicitly. Wayland only: the move grab's
  leave (within `MINI_GRAB_LEAVE_MS` of a drag) is ignored and resizes
  re-pin the size hints. macOS only: the Metal layers are pinned to
  top-left gravity (no stretched frame on resize). Windows only: the
  window is opaque (iced's DX12 surface cannot be transparent), sized
  to the capsule, DWM-rounded; Open/Close replace the title on hover.
  Its lyrics toggle never resizes it (until the next frame, a resize
  shows the last one stretched or beside an empty band): the window
  keeps the open height, the capsule fills it, and a rounded window
  region (`mini_clip`, `clips_lyrics`) shows only the current capsule;
  reapplied on every resize (DPI) and removed for the classic windows.
  Synced ticker (`ticker_lines`): no verse is
  ever cut. Each is broken once at the size it takes as the current
  line (`ticker_verse`, steps down `MINI_TICKER_SIZES` when long, by
  the verse alone) and keeps those lines current or not: no word
  hops lines. Neighbors (±1, ±2) always show; rows fade toward the
  ticker edges (`wheel_rows`, `MINI_EDGE_FADE`), never the current
  verse, so long verses still show what is before and after them.
  It renders as a wheel (`wheel_layout`, current line on the center
  band) and glides 450ms between lines (`TickerGlide`, `wheel_frame`).
  `update` calls `verse_sync` after every message (the position
  changes in many handlers); far seeks, new songs and disabled
  animations jump instead of gliding.
