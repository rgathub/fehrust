# Architecture

fehrust is a Windows-only image and video viewer modelled on feh. It is one Rust binary that calls Win32, Direct2D, DirectWrite and WIC directly through the `windows` crate. There is no cross-platform GUI layer. Video playback uses libmpv, which is loaded at run time.

This document explains how the pieces fit together. The README covers usage. `docs/test-plan.md` covers testing.

## Startup

`main.rs` parses the command line into `config::Options` (clap) and calls `app::run` (in `src/app/modes.rs`).

- **List modes** (`--list`, `--customlist`, `--loadable`, `--unloadable`) collect the files, print one line per file to stdout and exit. They open no window.
- **`--multiwindow`**: `app::run_multiwindow` opens one window per image, each with its own `AppState`.
- **Normal mode** builds one `AppState`:
  1. collects the file list;
  2. starts URL downloads and a `-r` scan if needed;
  3. creates the window and the Direct2D render target;
  4. enters `window::run_message_loop`.

## Threads and messages

All application state lives on **one UI thread**. `AppState` (`src/app.rs`) holds it. Its methods are split by concern under `src/app/`:

| File | Concern |
|---|---|
| `loading.rs` | decoding, remote images, recursive discovery, list reloads |
| `navigation.rs` | next/previous, zoom to fit, painting a frame, resize, timers |
| `file_operations.rs` | delete, move, save a copy |
| `video.rs` | the libmpv player |
| `info.rs` | `--info` |
| `animation.rs` | animated GIF playback |
| `modes.rs` | startup (`app::run`): list modes, window creation, thumbnail setup |
| `rendering.rs` | the window title |

`window.rs` holds the window procedure. It gets the `AppState` pointer from `GWLP_USERDATA` and dispatches each message to `AppState`, `input.rs` or `menu.rs`.

Anything slow runs on a **worker thread**. A worker sends its result over a channel, then posts a custom message so that the UI thread drains the channel:

| Message | Sent by | Handled in |
|---|---|---|
| `WM_FILE_CHANGED` (`WM_USER+1`) | `filewatcher.rs`, for `--auto-reload` | `window.rs` → `AppState::reload_file_list` |
| `WM_REMOTE_IMAGE` (`+2`) | URL download workers (`http.rs`) | `app/loading.rs` |
| `WM_IMAGE_LOADED` (`+3`) | decode workers | `app/loading.rs` |
| `WM_FILE_DISCOVERED` (`+4`) | the `-r` scan | `app/loading.rs` |
| `WM_MPV_WAKEUP` (`+5`) | libmpv's wakeup callback | `app/video.rs` |
| `WM_INFO_READY` (`+6`) | the `--info` command runner | `app/info.rs` |

Workers that matter at exit are tracked in `AppState::worker_handles`, and finished ones are pruned. Download threads are not joined at exit, because a stalled download could otherwise hold the window open for its whole timeout. Cancellation uses shared `AtomicBool`s (`load_cancel`, `background_cancel`).

Decoders run inside `catch_unwind`. A panicking decoder shows "decoder crashed" for that file; the process keeps running.

## The file list

`filelist.rs` holds the ordered list and the index of the current file. **The list is the source of truth for "the current file".** Delete, move, actions, wallpaper and rotate-and-save all act on `filelist.current()`.

The list can change after startup, when a scan, `--auto-reload` or a download adds files. Whenever that happens, the file on screen must stay selected:

- new files are merged in (`merge_new_files`). The list is re-sorted, or with `-z` the new files are shuffled in after the current one;
- then the current file is selected again with `jump_to` or `retain_existing`.

Files removed from the list with the Delete key are remembered in `removed_from_list`, so a reload doesn't bring them back. Thumbnail mode keeps its own selection, `thumbnail_view.selected`, separate from the list's current file.

`--filelist` reads UTF-8 or UTF-16 text. `--filelist-save` writes a temporary file and renames it over the target.

## Images

1. `image_loader.rs` decodes with WIC on a worker thread. The result is 32-bit premultiplied BGRA pixels, plus the frames and delays for animated GIFs.
2. On the UI thread, `loaded_from_pixels` turns the pixels into a WIC bitmap.
3. `renderer.rs` uploads the bitmap to a Direct2D bitmap and draws it, with:
   - the view transform: zoom, pan, rotation and flips, from `transforms.rs`;
   - a checkerboard behind transparent pixels;
   - the filename and info overlays (`overlay.rs`, with text drawn by DirectWrite).

EXIF orientation (`exif.rs`) is applied to the view before zoom-to-fit, so a turned photo fits the window. `jpeg_rotate.rs` saves a rotation:

- a JPEG that has an EXIF orientation tag is rotated losslessly, by rewriting only that tag in place. If the tag can't be written, the save fails rather than re-encoding the JPEG;
- any other image is re-encoded into a temporary file, which `ReplaceFileW` then puts in place of the original. That keeps the file's creation time and permissions.

## Video

`src/video/` plays video through `libmpv-2.dll`:

- `ffi.rs` loads the DLL from the exe's folder at run time; nothing links to it at build time.
- `player.rs` renders into a disabled child window of the main window.
- `view.rs` maps fehrust's zoom, pan, rotation and flips onto mpv properties.

`third_party/libmpv.lock` (x86_64) and `third_party/libmpv-arm64.lock` pin the DLL's download URL and SHA-256. `third_party/libmpv/fetch.ps1` downloads the DLL and checks that hash. The `libmpv` workflow builds an LGPL DLL in a container and publishes it as a prerelease.

## Paths

Every path handed to Win32 goes through `paths.rs`:

- `verbatim` adds the `\\?\` prefix, which file APIs need for paths longer than 260 characters;
- `for_shell` removes it for shell APIs such as the Recycle Bin. It refuses a path that would then name a different file.

## Running external commands

These are the security-sensitive paths, because file names come from whoever made the files.

- **`--info`**:
  - `format.rs::expand_command` expands the template; `info_command.rs` runs it through `cmd /D /S /C`.
  - `%f`, `%n`, `%F` and `%N` are always written as one quoted argument, with `%` escaped. A file name can therefore never become cmd syntax.
  - The command runs in a job object, with a timeout and a cap on its output, and everything it starts is stopped with it.
- **Custom actions** (`actions.rs`) run with no shell. The template is split into arguments *before* `%f` and `%n` are filled in, so a file name with spaces stays one argument. That does not protect an action that starts a shell itself, such as `cmd /c`, which reads the file name again as part of its command.

## Other modules

| Module | Purpose |
|---|---|
| `keybindings.rs` | maps keys to `Action`s, with user overrides |
| `input.rs` | keyboard, mouse wheel and drag handling |
| `menu.rs` | the context menu, and which commands are allowed in thumbnail mode |
| `thumbnail.rs` | the thumbnail grid layout and its cache |
| `http.rs` | downloads URLs into a cache with a size limit, and evicts the oldest files |
| `filewatcher.rs` | `FindFirstChangeNotificationW`, throttled to one message per 200 ms |
| `wallpaper.rs` | `SystemParametersInfoW`, plus the wallpaper style values in the registry |
| `format.rs` | the `%` codes for `--title`, `--info` and the list modes |
| `metrics.rs` | `--performance-metrics` tracing to `perf.log` |

## Tests

- **Unit tests** sit inline in `mod tests`. For the larger modules (config, exif, filelist, keybindings, renderer) they sit in a sibling `*_tests.rs` file, which the module pulls in with `#[path = "..."]`.
- **Integration tests** in `tests/` run the built binary: `cli_test.rs`, `image_loader_test.rs` and `ui_smoke_test.rs`.
- **Tests that need a desktop session**, such as the renderer, file watcher and UI smoke tests, run on CI's Windows runner.
- **Ignored tests** need libmpv or touch the real Recycle Bin.

CI enforces formatting, clippy with warnings as errors, the tests, and at least 55% line coverage.

## Build and release

- **CI** (`ci.yml`): formatting, clippy, build and tests, coverage, and a check that the installer can be built. On ARM64 it also installs and uninstalls the result (`installer/validate.ps1`, shared with the release workflow) and runs the video tests.
- **Release** (`release.yml`): runs on a `v*` tag.
  - Two read-only jobs run side by side, each once on x86_64 and once on ARM64. One runs clippy.
  - The other checks that the tag matches `Cargo.toml` and that the changelog has a section for it, runs `cargo audit` (on x86_64 only, as it just reads `Cargo.lock`), builds, smoke-tests the binary and runs the tests. It uses no build cache, so `fehrust.exe` is compiled in that run from the sources `Cargo.lock` pins. `libmpv-2.dll` is a prebuilt download, checked against the SHA-256 in its lock file.
  - The build job then builds the ZIP and the Inno Setup installer (`installer/fehrust.iss`), installs and uninstalls it to check the result, and uploads both files.
  - Once both have passed, a separate job with write access signs build provenance for both architectures' files and publishes the GitHub Release.

The installer is per-user. It adds its folder to the user `PATH` as a `REG_EXPAND_SZ` value, and adds Open With entries for the image and video formats fehrust supports.
