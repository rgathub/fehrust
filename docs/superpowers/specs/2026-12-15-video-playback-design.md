> **Note:** this is the original design from 2026-12-15, kept for history. It may not match the current code.

# Video playback design

## Intent

fehrust users browse camera/phone folders that mix photos and video clips.
Today videos are skipped entirely. They should appear in the file list and
play in the same window, so the user never needs a separate player while
flicking through a folder. Format coverage should be wide (MP4, MOV, MKV,
WebM, HEVC, AV1, ...), not limited to codecs installed on the PC.

## Goals

- Video files appear in the list alongside images and play when navigated to.
- Sound, pause, seek, mute.
- Fitted to the window; zoom, pan, rotate and flip work as closely to images as possible.
- Slideshow waits for a video to finish before advancing.
- A video that cannot play shows an error, the same way a broken image does.

## Non-goals

- Editing, trimming, transcoding, or saving rotated video.
- Playlists, subtitles UI, audio track selection, streaming URLs.
- Video thumbnails in thumbnail mode (first version shows a placeholder tile).

## Anti-goals

- Breaking image viewing when video support is unavailable. fehrust must
  still start and show images if the mpv DLL is missing.
- Making fehrust GPL. It is MIT; only an LGPL build of libmpv/FFmpeg may ship.
- Slowing image navigation (mpv must not be initialised until a video is shown).

## Approaches considered

- **A. Embed libmpv (chosen).** mpv (FFmpeg underneath) renders into a child
  window of fehrust and handles audio, A/V sync, seeking and hardware
  decoding. Least code, most robust. Cost: ships `libmpv-2.dll`; video is
  drawn by mpv, not fehrust's Direct2D renderer, so zoom/pan map onto mpv
  properties and differ slightly from images.
- **B. Link FFmpeg libraries directly (`ffmpeg-next`).** Frames go through the
  existing renderer, audio via WASAPI. Identical behaviour to images, but
  A/V sync, buffering, seeking and HW decode are large, risky work, and every
  build machine needs FFmpeg dev files.
- **C. Spawn `ffmpeg.exe` and read raw frames.** Simple build, but audio,
  pause and seek are awkward (seek = restart process) and it is slowest.

The user picked A.

## Decided behaviour

- **File types:** mp4, m4v, mov, mkv, webm, avi, wmv, flv, mpg, mpeg, ts,
  m2ts, 3gp. Treated as list entries like images (sorting, filters, delete,
  move, recycle all apply). Dimension filters (`--min-dimension` etc.) skip
  videos rather than probing them.
- **Playback:** navigating onto a video starts it playing with sound, fitted
  to the window. It plays once and holds on the last frame.
- **Keys** (the original idea of Space/Left/Right/`m` conflicts with existing
  Next/Prev/Move bindings, so):
  - `p` toggles pause on the video (it already pauses the slideshow; on a
    video it pauses both).
  - `[` / `]` seek back / forward 5 s.
  - `u` toggles mute.
  - All existing navigation keys keep working and move to the next file.
  - These are new `Action`s, rebindable via the existing keybinding config.
- **Slideshow:** on a video the slideshow timer is suspended; when the video
  ends the slideshow advances (respecting `on_last_slide`). If paused, it
  stays paused.
- **Info/caption:** filename, caption and info overlays show for videos
  while toggled on (they stay on screen, not a brief flash), with the info
  overlay adding elapsed / total time. They follow the same toggles and
  roughly the same position as for images, but need not match the image
  overlays' look exactly. *(Builder's call, confirmed in review.)*
- **Multi-window mode (`--multiwindow`):** videos are not played; their
  window shows a "video playback is not available in multi-window mode"
  message. Avoids many players playing sound at once. *(Builder's call.)*
- **Filter modes (`--loadable` / `--unloadable`):** videos are excluded from
  both outputs, exactly as today (they were never in the list before), so
  existing scripts see no change. *(Builder's call.)*
- **Rotate-and-save:** refused for videos with a message, as for multi-frame
  files. View rotation/flip (non-saving) applies to the video.
- **Save Copy / wallpaper:** Save Copy works (copies file). Wallpaper is
  refused for videos.
- **Errors:** if `libmpv-2.dll` is missing or fails to load, video files show
  "Video playback needs libmpv-2.dll next to fehrust.exe" in place of the
  image. If mpv cannot open a file, its error text is shown.

## Technical decisions

- **Loading libmpv:** at runtime with `LoadLibraryW` from the exe's directory
  (`libloading` or plain Win32), with a small hand-written FFI for the ~12
  functions needed (`mpv_create`, `mpv_initialize`, `mpv_set_option_string`,
  `mpv_command`, `mpv_set_property(_string)`, `mpv_get_property`,
  `mpv_observe_property`, `mpv_wait_event`, `mpv_set_wakeup_callback`,
  `mpv_terminate_destroy`, `mpv_error_string`, `mpv_free`). No link-time
  dependency, so CI builds and tests do not need mpv.
- **Window:** one mpv instance created lazily on the first video and reused.
  mpv renders into a child window (`wid` option) sized to the client area,
  shown only while a video is current and hidden otherwise. The child is
  created disabled (`WS_DISABLED`) so mouse/keyboard input reaches the main
  window; mpv's own input is off (`input-default-bindings=no`,
  `input-vo-keyboard=no`, `osc=no`).
- **Events:** the wakeup callback posts a `WM_APP` message to the main
  window; the UI thread drains `mpv_wait_event(0)` there. Never call mpv from
  the wakeup callback.
- **Overlays:** Direct2D cannot draw over the child window, so for videos
  the filename, caption and info overlays are drawn by mpv as a persistent
  `osd-overlay` (ASS text), updated on toggle, navigation, and once a second
  while the info overlay is on (for the time display). Errors are drawn by
  the existing Direct2D path on the main window, with the child hidden.
- **Mapping view controls:** zoom → `video-zoom` (log2 of factor), pan →
  `video-pan-x/y` (fraction of video size), rotation → `video-rotate`,
  flips → `vf` `hflip`/`vflip`. Fit/actual size map to `video-zoom` 0 and the
  equivalent of 1:1.
- **Options:** `keep-open=yes`, `hwdec=auto-safe`, `vo=gpu` (default).
  Volume and mute persist for the session only.
- **Shutdown:** `mpv_terminate_destroy` before the window is destroyed and
  before COM is uninitialised (respect `AppState` drop order:
  `image_loader` stays last).

## Shipping and licensing

- Release zip and installer include `libmpv-2.dll` from a pinned **LGPL**
  libmpv build for Windows x86_64, downloaded in the release workflow and
  verified by SHA-256.
- Ship the LGPL licence text and a notice naming the libmpv/FFmpeg version
  and where its source is available (`THIRD_PARTY_NOTICES.md`).
- `libmpv-2.dll` ships as a separate file next to `fehrust.exe` (not
  embedded in the exe): one `[Files]` line in `installer/fehrust.iss` and one
  `Copy-Item` in the zip step of `.github/workflows/release.yml`.
- The installer registers "Open with" entries for the video extensions, and
  the release workflow's install/uninstall validation checks those entries
  and that `libmpv-2.dll` is installed.
- README documents video support, the DLL, and the new keys.

## Testing

- Unit tests: extension detection, key parsing for new actions, zoom/pan
  mapping maths, slideshow-on-video logic, missing-DLL path (load from an
  empty dir returns a clear error).
- An `#[ignore]` integration test that plays a tiny fixture video when
  `libmpv-2.dll` is present (run locally / in release CI after download).
- Manual check in the real app: play, pause, seek, mute, zoom/pan, slideshow
  advance, navigate away mid-playback, delete a playing video, exit cleanly.

## Left to the builder

- Choice between `libloading` and raw `LoadLibraryW`/`GetProcAddress`.
- Exact source of the pinned LGPL libmpv build, as long as it is LGPL,
  x86_64, pinned and checksummed.
- Module layout (suggested `src/video.rs` for FFI + player, `src/app/video.rs`
  for AppState glue).
- Placeholder tile design for thumbnail mode.

## Branch

`feature/video-playback`, branched from `fix/code-review-followups` (PR #26).
Merge `main` in once #26 is merged.
