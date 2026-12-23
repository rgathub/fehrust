> **Note:** this is the original plan from 2026-12-15, kept for history. It may not match the current code.

# Video Playback Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Show video files in fehrust's file list and play them (sound, pause, seek, mute) in the main window using libmpv.

**Architecture:** `libmpv-2.dll` is loaded at runtime from the exe's folder through a small hand-written FFI. One lazily created mpv instance renders into a disabled child window of the main window; mpv's wakeup callback posts a window message and the UI thread drains events. View controls and overlays are mapped onto mpv properties and an ASS `osd-overlay`.

**Tech Stack:** Rust 2024, `windows` 0.62 (Win32), libmpv client API (C, runtime-loaded), Inno Setup, GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-15-video-playback-design.md`

## Global Constraints

- fehrust stays MIT; only an **LGPL** libmpv build may ship.
- fehrust must start and show images when `libmpv-2.dll` is missing; no link-time dependency on mpv; `cargo build` / `cargo test` / CI need no mpv.
- mpv is not initialised until the first video is shown.
- Video extensions: mp4, m4v, mov, mkv, webm, avi, wmv, flv, mpg, mpeg, ts, m2ts, 3gp.
- Keys: `p` pause (video and slideshow), `[` / `]` seek -5 s / +5 s, `u` mute. Existing bindings unchanged.
- mpv options: `keep-open=yes`, `hwdec=auto-safe`, `input-default-bindings=no`, `input-vo-keyboard=no`, `osc=no`.
- Missing DLL message, verbatim: `Video playback needs libmpv-2.dll next to fehrust.exe`
- Multi-window message, verbatim: `Video playback is not available in multi-window mode`
- `image_loader` remains the last field of `AppState`; the video player field goes before it and is destroyed (`mpv_terminate_destroy`) before the window is destroyed.
- Commit messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Every task ends green on: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`.

## Review Focus

1. **Deleting or moving the video that is playing.** mpv holds the file open, so recycle/move would fail. Expected: playback is stopped (`stop` command) before the file operation, and the operation succeeds. → Task 6.
2. **Navigating away mid-playback.** Expected: sound stops immediately, the child window hides, and an image shows normally. → Task 6.
3. **Resize / fullscreen toggle while a video plays.** Expected: the child window tracks the client area exactly. → Task 6.
4. **Exit while a video plays.** Expected: clean exit code 0, no crash, no orphaned audio. → Task 6.
5. **Corrupt or unsupported video.** Expected: mpv's error text shown in place of the image; navigation keeps working. → Task 5 (event mapping) and Task 6.

---

### Task 1: Recognise video files

**Files:**
- Modify: `src/filelist.rs`, `src/filelist_tests.rs`, `src/app.rs` (filter modes), `src/app/loading.rs` (`accepts_dimensions`)

**Interfaces:**
- Produces: `pub const VIDEO_EXTENSIONS: &[&str]`, `pub fn is_video_file(path: &Path) -> bool` in `src/filelist.rs`. Files accepted by the list = `is_image_file || is_video_file`.

- [ ] **Step 1: Write failing tests** in `src/filelist_tests.rs`:
  - `is_video_mp4_and_upper_mkv`: `is_video_file("a.mp4")`, `is_video_file("B.MKV")` true; `is_video_file("a.jpg")` false.
  - `collect_includes_videos`: temp dir with `a.jpg`, `b.mp4`, `c.txt` → `FileList::collect` yields 2 files.
  - `filter_dimensions_skips_videos_without_probing`: a list with `b.mp4` (non-decodable bytes) loses it after `filter_dimensions` with any bounds, without error.
- [ ] **Step 2: Run** `cargo test filelist` → FAIL (`is_video_file` not found).
- [ ] **Step 3: Implement** `is_video_file` and accept videos in collection; in `filter_dimensions` and `accepts_dimensions` drop videos; in the `--loadable`/`--unloadable` modes (`src/app.rs` ~line 286–330) skip videos so they appear in neither output.
- [ ] **Step 4: Run** `cargo test` → PASS.
- [ ] **Step 5: Commit** `Recognise video files in the file list`.

### Task 2: Video key actions

**Files:**
- Modify: `src/keybindings.rs`, `src/keybindings_tests.rs`

**Interfaces:**
- Produces: `Action::SeekBack`, `Action::SeekForward`, `Action::ToggleMute` (`Action::Pause` reused). Default bindings: `VK_OEM_4` (`[`) → SeekBack, `VK_OEM_6` (`]`) → SeekForward, `VK_U` → ToggleMute. Key names `"["`/`"bracketleft"`, `"]"`/`"bracketright"`, `"u"` parse. Action names `"seek_back"`, `"seek_forward"`, `"toggle_mute"` parse in config.

- [ ] **Step 1: Write failing tests:** `default_bindings_include_video_keys` (the three mappings above, and `VK_SPACE` still → `Next`, `VK_M` still → `Move`); `video_actions_parse_from_config` (`"seek_forward = ]"` style line, matching the existing config syntax, binds `]`).
- [ ] **Step 2: Run** `cargo test keybindings` → FAIL.
- [ ] **Step 3: Implement** the enum variants, defaults and parsing. In `src/input.rs` add match arms that call `state.video_seek(-5.0)`, `state.video_seek(5.0)`, `state.video_toggle_mute()` — define these in Task 6; until then add them as no-op methods in `src/app/video.rs` (create the file with just these stubs).
- [ ] **Step 4: Run** `cargo test` → PASS.
- [ ] **Step 5: Commit** `Add seek and mute key actions`.

### Task 3: Runtime-loaded libmpv bindings

**Files:**
- Create: `src/video/mod.rs`, `src/video/ffi.rs`
- Modify: `src/main.rs` (`mod video;`)

**Interfaces:**
- Produces:
  - `pub struct MpvLib` holding the `HMODULE` and function pointers for `mpv_create, mpv_initialize, mpv_set_option_string, mpv_command, mpv_set_property_string, mpv_get_property, mpv_observe_property, mpv_wait_event, mpv_set_wakeup_callback, mpv_terminate_destroy, mpv_error_string, mpv_free`, with `#[repr(C)]` types for `mpv_event`, `mpv_event_property`, `mpv_event_end_file` and the `MPV_FORMAT_*` / `MPV_EVENT_*` constants used.
  - `pub fn MpvLib::load_from(dir: &Path) -> Result<MpvLib, VideoError>`; `pub fn MpvLib::load() -> Result<MpvLib, VideoError>` (dir of `std::env::current_exe()`).
  - `pub enum VideoError { MissingLibrary, Mpv(String) }` with `Display`; `MissingLibrary` displays the verbatim missing-DLL message.

- [ ] **Step 1: Write failing test** `load_from_empty_dir_reports_missing_library`: `MpvLib::load_from(tempdir)` → `Err(VideoError::MissingLibrary)` and its `to_string()` equals the verbatim message.
- [ ] **Step 2: Run** `cargo test video` → FAIL.
- [ ] **Step 3: Implement** with `LoadLibraryExW(path, None, LOAD_WITH_ALTERED_SEARCH_PATH)` and `GetProcAddress` (no new crate); a missing symbol is `VideoError::Mpv("libmpv is missing <name>")`. Add needed `windows` features (`Win32_System_LibraryLoader`) to `Cargo.toml`.
- [ ] **Step 4: Run** `cargo test` → PASS.
- [ ] **Step 5: Commit** `Load libmpv at runtime`.

### Task 4: Map view controls to mpv properties

**Files:**
- Create: `src/video/view.rs`

**Interfaces:**
- Produces `pub struct VideoView { zoom: f64, fit_zoom: f64, pan_x: f64, pan_y: f64, rotation: f64, flip_h: bool, flip_v: bool, video_w: u32, video_h: u32 }` and `pub fn mpv_properties(&self) -> Vec<(&'static str, String)>` returning `video-zoom`, `video-pan-x`, `video-pan-y`, `video-rotate`, `vf`.

- [ ] **Step 1: Write failing tests:**
  - `fit_is_zoom_zero`: zoom == fit_zoom → `video-zoom` = `"0"`.
  - `double_fit_is_one`: zoom == 2·fit_zoom → `"1"` (log2 ratio).
  - `pan_is_fraction_of_scaled_video`: pan_x of half the displayed video width → `video-pan-x` = `"0.5"` (sign matching fehrust's pan direction: content moves right for positive `pan_x`).
  - `rotation_is_normalised`: rotation −90 → `video-rotate` = `"270"`.
  - `flips_become_filters`: (true,false) → `vf` = `"hflip"`; (true,true) → `"hflip,vflip"`; none → `""`.
- [ ] **Step 2: Run** `cargo test video::view` → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `Map zoom, pan, rotate and flip onto mpv`.

### Task 5: Video player

**Files:**
- Create: `src/video/player.rs`
- Add fixture: `tests/fixtures/tiny.mp4` (≤ 50 KB, 1 s, with audio track)

**Interfaces:**
- Consumes: `MpvLib`, `VideoError` (Task 3), `VideoView` (Task 4).
- Produces:
  - `pub const WM_MPV_WAKEUP: u32 = WM_USER + 5;` (in `src/app.rs` next to the others).
  - `pub struct VideoPlayer` with:
    - `pub fn new(lib: MpvLib, parent: HWND) -> Result<Self, VideoError>` — creates the disabled child window (`WS_CHILD | WS_DISABLED`, hidden), creates/initialises mpv with the Global Constraints options plus `wid=<child>`, observes `time-pos` and `duration` (double), sets the wakeup callback to `PostMessageW(parent, WM_MPV_WAKEUP, 0, 0)`.
    - `pub fn play(&mut self, path: &Path)`, `pub fn stop(&mut self)` (command `stop`, hides child), `pub fn toggle_pause(&mut self)`, `pub fn seek(&mut self, seconds: f64)` (`seek <s> relative`), `pub fn toggle_mute(&mut self)`, `pub fn set_bounds(&self, width: i32, height: i32)`, `pub fn apply_view(&self, view: &VideoView)`, `pub fn set_overlay(&self, ass: &str)` (`osd-overlay` id 1, format `ass-events`; empty string removes it), `pub fn is_paused(&self) -> bool`.
    - `pub fn drain_events(&mut self) -> Vec<VideoEvent>` calling `mpv_wait_event(0)` until `MPV_EVENT_NONE`.
  - `pub enum VideoEvent { Started { width: u32, height: u32 }, Time { position: f64, duration: f64 }, Ended, Failed(String) }` — `Ended` for `END_FILE` reason EOF; `Failed` for reason ERROR with `mpv_error_string`.
  - `impl Drop for VideoPlayer`: `mpv_terminate_destroy`, then `DestroyWindow(child)`.

- [ ] **Step 1: Write failing `#[ignore = "needs libmpv-2.dll"]` test** `plays_fixture_to_end`: create a hidden top-level window, `VideoPlayer::new(MpvLib::load_from(<dir of env var FEHRUST_MPV_DIR>))`, `play(tiny.mp4)`, pump messages up to 5 s; events contain `Started{..}` then `Ended`.
- [ ] **Step 2: Write failing `#[ignore]` test** `corrupt_file_reports_failure`: play a file of random bytes named `.mp4` → `Failed(_)` within 5 s.
- [ ] **Step 3: Run** `cargo test -- --ignored video::player` with the DLL available locally → FAIL.
- [ ] **Step 4: Implement.** Event mapping is a pure `fn map_event(ev: &mpv_event) -> Option<VideoEvent>`; give it a non-ignored unit test built from hand-made `mpv_event` structs for EOF and ERROR end-file reasons.
- [ ] **Step 5: Run** `cargo test` (PASS) and `cargo test -- --ignored video::player` locally (PASS).
- [ ] **Step 6: Commit** `Add libmpv video player`.

### Task 6: Play videos in the viewer

**Files:**
- Modify: `src/app.rs` (field `video: VideoState` placed before `image_loader`), `src/app/loading.rs`, `src/app/navigation.rs`, `src/app/file_operations.rs`, `src/app/video.rs`, `src/input.rs`, `src/window.rs`, `src/app/modes.rs` / multiwindow code in `src/app.rs`

**Interfaces:**
- Consumes: `VideoPlayer`, `VideoEvent`, `WM_MPV_WAKEUP` (Task 5); `VideoView` (Task 4); `is_video_file` (Task 1).
- Produces in `src/app/video.rs`:
  - `enum VideoState { Unloaded, Unavailable(String), Ready(VideoPlayer) }` (lazily moves out of `Unloaded` on first video).
  - `AppState::show_video(&mut self, path: &Path)`, `AppState::stop_video(&mut self)`, `AppState::handle_mpv_wakeup(&mut self, hwnd: HWND)`, `AppState::video_seek(&mut self, s: f64)`, `AppState::video_toggle_mute(&mut self)`, `AppState::is_showing_video(&self) -> bool`.
  - Pure `fn slideshow_on_video_end(paused: bool, at_last: bool, on_last: OnLastSlide) -> SlideshowStep` with `enum SlideshowStep { Stay, Next, Hold, Quit }`.

- [ ] **Step 1: Write failing tests** for `slideshow_on_video_end`: paused → `Stay`; not last → `Next`; last with `Hold` → `Hold`; last with `Quit` → `Quit`; last with `Resume` → `Next`.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement the glue:**
  - `load_current_image`: always `stop_video()` first; if current file `is_video_file`, `show_video` instead of spawning the decode worker. `Unavailable(msg)` / `Failed(msg)` set the existing load-error display with `msg`.
  - Slideshow timer is killed while a video shows; `VideoEvent::Ended` applies `slideshow_on_video_end` when a slideshow delay is set.
  - `p` on a video toggles video pause and the slideshow `paused` flag together.
  - Zoom/pan/rotate/flip handlers call `apply_view` when showing a video (fit zoom = from `Started` dimensions and client size).
  - `WM_SIZE` / fullscreen → `set_bounds`. `wnd_proc` routes `WM_MPV_WAKEUP` to `handle_mpv_wakeup`.
  - `delete_current_from_disk`, `move_current_to_directory`: `stop_video()` before the file operation.
  - Rotate-and-save and wallpaper on a video: refuse with a message (`"Rotate and save is not supported for videos"`, `"Videos cannot be set as wallpaper"`).
  - Multi-window mode: video files show the verbatim multi-window message.
  - `WM_DESTROY`: drop the player (set `VideoState::Unloaded`) before the window goes.
- [ ] **Step 4: Run** `cargo test` → PASS.
- [ ] **Step 5: Manual check in the real app** with the DLL next to `target/debug/fehrust.exe`, on a folder with images, `tiny.mp4`, a longer clip and a corrupt `.mp4`: play/pause/seek/mute, zoom/pan/rotate/flip, resize and fullscreen, navigate away mid-play (audio stops), `e` on a playing video (recycled), slideshow `-D 2` advances after the clip ends, corrupt file shows an error, quit mid-play exits 0. Remove the DLL: images work, video shows the missing-DLL message.
- [ ] **Step 6: Commit** `Play videos in the viewer`.

### Task 7: Overlays and thumbnails for videos

**Files:**
- Modify: `src/overlay.rs`, `src/app/video.rs`, `src/thumbnail.rs`

**Interfaces:**
- Produces: `pub fn video_overlay_ass(filename: Option<&str>, caption: Option<&str>, info: Option<&str>, position: f64, duration: f64) -> String` in `src/overlay.rs`; `pub fn format_time(seconds: f64) -> String` (`"m:ss"`, or `"h:mm:ss"` from one hour).

- [ ] **Step 1: Write failing tests:** `format_time(65.4)` = `"1:05"`, `format_time(3725.0)` = `"1:02:05"`; `video_overlay_ass` with only filename contains the filename and no time; with info contains `"1:05 / 2:00"`; ASS special chars `{`, `}` and `\` in a filename are escaped; all `None` → `""`.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement**; in `src/app/video.rs` call `set_overlay` on toggle, navigation and each `VideoEvent::Time` while info is on (throttled to whole-second changes). Thumbnail mode draws a placeholder tile (dark tile with a play triangle and the filename) for videos instead of decoding.
- [ ] **Step 4: Run** `cargo test` → PASS; manual: toggle `d`/`i` on a playing video, time ticks; thumbnail mode shows placeholders.
- [ ] **Step 5: Commit** `Show overlays and thumbnail placeholders for videos`.

### Task 8: Ship libmpv with releases

**Files:**
- Modify: `.github/workflows/release.yml`, `installer/fehrust.iss`, `README.md`, `CHANGELOG.md`
- Create: `THIRD_PARTY_NOTICES.md`, `third_party/libmpv.lock` (URL + SHA-256 + version + source link)

- [ ] **Step 1:** Pick a pinned LGPL x86_64 libmpv build; record URL, version, SHA-256 and source location in `third_party/libmpv.lock`. Verify the build's licence is LGPL (not GPL) from its release notes or `mpv --version` configuration output, and note the evidence in the lock file.
- [ ] **Step 2:** Release workflow: before packaging, download, verify SHA-256 (fail on mismatch), extract `libmpv-2.dll` to `target/release/`; then run `cargo test -- --ignored video` with `FEHRUST_MPV_DIR=target/release`. Zip step copies `libmpv-2.dll` and `THIRD_PARTY_NOTICES.md`.
- [ ] **Step 3:** `fehrust.iss`: `[Files]` lines for `libmpv-2.dll` and `THIRD_PARTY_NOTICES.md`; `OpenWithList` entries for every video extension in Global Constraints.
- [ ] **Step 4:** Installer validation in the workflow: assert `libmpv-2.dll` installed; add the video extensions to both the install and uninstall extension lists.
- [ ] **Step 5:** README: video support, keys, the DLL, multi-window limitation. CHANGELOG entry. `THIRD_PARTY_NOTICES.md`: libmpv/FFmpeg version, LGPL text reference, source URL, how to replace the DLL.
- [ ] **Step 6:** Verify the workflow locally as far as possible (run the download+checksum script in PowerShell; build the installer with Inno Setup if installed) and run `cargo test`.
- [ ] **Step 7: Commit** `Ship libmpv with releases`.
