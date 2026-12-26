# Cast

Playing on network speakers. Read before changing this area.

## Cast

- **Cast** (`yutu-cast`, `yutu-ui/src/cast.rs`, `cast` feature): a
  speaker is one more `AudioOut` variant (`AudioOut::Cast`), so every
  playback contract above holds unchanged. Picking a device parks the
  local backend and reloads the current song there via the autoload
  path (same position, same play/pause, no history entry); the slider
  adopts the speaker's own volume (never pushes ours) and the local
  level comes back on return. "This computer" keeps playing; a device
  that drops returns paused (never blasts the laptop). Devices fetch
  audio from the sink's relay (LAN address of the route to the device,
  one random token at a time, GET/HEAD + Range), never from YouTube.
  Sink calls never block; seek is refused until the device holds the
  media (the UI's queued-seek retry covers it) and duration reads 0
  until then. EQ is honestly off while casting. AirPlay/Alexa are out
  of scope (no public sender protocol). Cast certs are self-signed:
  not verified, like every open sender.
