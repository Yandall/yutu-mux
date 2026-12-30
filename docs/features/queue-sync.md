# Queue sync

The queue on the YouTube Music account: continue here what another
device played, and there what this one did. Read before changing this
area. Code: `yutu_core::cloud_queue` (requests), `yutu-ui`
`cloud_queue.rs` (when), `play_report.rs` (plays).

## What YouTube Music does

Undocumented; read from the web player and checked on a signed-in
Premium session (Dec 2026).

- **Read**: `next` with `watchNextType: WATCH_NEXT_TYPE_GET_QUEUE`
  answers the queue played last: rows (about 50, then
  `nextContinuationData` pages, each opening with the current song
  again), the selected row, `currentVideoEndpoint` with
  `startTimeSeconds`, and `musicQueueRestorationInfo` with
  `lastWatchTimestamp`.
- **Write**: `next` for one song answers `queueContextParams`;
  `music/get_queue` with that token and `INSERT_AT_END` appends songs.
  Its rows name the queue (`playlistId` `QP...`).
- **A written queue is invisible until a play comes from it**: the
  `player` request carries the queue id as `playlistId`, so its
  tracking URLs do too. The play ping makes that queue the current one
  and its song the current song. A play without the id starts a new
  one-song queue on the account.
- **The position is the seconds heard in that play**: the sum of the
  `st..et` stretches of its watch-time pings. `cmt` and absolute
  positions are ignored, so after a skip inside a song, or a song
  resumed midway, other devices resume at the time heard. Never fake a
  stretch to fix it: that would be listening that did not happen.
- Songs YouTube Music will not queue are dropped by the server.
- The web player only restores a queue for Premium accounts
  (`IS_SUBSCRIBER`). Free accounts are untested here.

## What the app does

- **Switch**: `sync_queue` pref, on by default, Settings, Account and
  `ctl sync-queue`. Needs a signed-in session and `report_plays`.
- **Sending** starts when a play counts (30 s, `should_report`), so
  skipped songs reach neither the history nor the queue. Then every
  15 s of listening and on pause. `plan` picks what the account's queue
  needs: nothing, an append, or a rewrite. A rewrite needs a new play,
  so mid-song only appends go out; other edits wait for the next song.
  Long queues send 200 songs around the current one. Local files are
  never sent. The Autoplay list is not part of the queue.
- **Receiving**: once per launch, within a minute, once the session is
  unlocked, and only if nothing was played or changed. The account's
  queue wins when `lastWatchTimestamp` is later than `queue_played_at`
  (when this device last played); a device that never kept that time
  only fills an empty queue. It loads paused at its position, unlike
  this device's own restored queue, which starts at 0:00.
- **Asking** (app already open): nothing played here for a minute
  (paused, stopped, run out), the main window focused and no other
  dialog or menu open: the account is checked once a minute (one
  request when nothing is new) and a newer, different queue opens
  `queue_offer_dialog`. Continue plays it at its position. Not now
  (also scrim and Esc) asks no more until this device plays again.
  Music starting here closes the dialog. YouTube Music does not say
  whether the other device is still playing.
