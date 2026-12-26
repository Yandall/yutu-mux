# Recognize song

Listening for a song and searching it. Read before changing this area.

## Recognize song

- **Recognize song** (`yutu_core::recognize`, `yutu_player::capture`,
  `yutu-ui/src/recognize.rs`, `recognize` feature, default on): the
  search pill's listen button opens a dialog that records "This
  computer" (Linux: `parec` on `@DEFAULT_MONITOR@`, else `pw-record`
  with `stream.capture.sink`; Windows/macOS: cpal loopback) or the
  microphone (`recognize_source` pref), as a child process or thread,
  never to disk. The fingerprint is our own code (`signature.rs`: FFT,
  peak picker, encoder) written to Shazam's signature layout. `Session` asks at
  `ASK_AFTER_SECS` (only after 1.5 s of sound, the service's retry
  hint defers), silence ends as "nothing playing". Only the signature,
  two random ids and a zero location go to Shazam (unofficial,
  experimental, rate limits surface as a wait). A match closes the
  dialog straight into a search for `artist title` (no result screen);
  that search's results put the song on top (`pin_heard`: songs half
  first, then a video, scored by `best_foreign_match`, weak matches
  keep the server order); the dialog shows no timer. Our own playback pauses while listening
  and resumes after. Live checks: `recognizes_a_known_clip_live` (core)
  and `recognizes_a_clip_through_the_run_live` (UI), both ignored,
  `YUTU_TEST_RECOGNIZE_FILE` = raw 16 kHz mono s16le.
