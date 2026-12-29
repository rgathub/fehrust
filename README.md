# fehrust

[![Open Source Helpers](https://codetriage.com/rgathub/fehrust/badges/users.svg)](https://codetriage.com/rgathub/fehrust)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/rgathub/fehrust/badge)](https://scorecard.dev/viewer/?uri=github.com/rgathub/fehrust)
[![OpenSSF Baseline](https://www.bestpractices.dev/projects/19010/baseline)](https://www.bestpractices.dev/en/projects/19010/baseline-1)

A fast, keyboard-driven image viewer for **Windows**, inspired by [feh](https://feh.finalrewind.org/). Built in Rust using native Windows APIs (Win32, Direct2D, WIC, DirectWrite) — no cross-platform GUI toolkit, no Electron, no bloat.

> **Testers wanted:** on different Windows setups, image formats and video. See [issue #38](https://github.com/rgathub/fehrust/issues/38) for what to test and how to report.

## Features

- **Hardware-accelerated rendering** via Direct2D
- **Broad format support** via Windows Imaging Component (WIC) — JPEG, PNG, BMP, GIF, TIFF, WebP, HEIF, AVIF, ICO, SVG, JXL, RAW, and camera formats such as CR2, NEF, ARW, and DNG
- **Animated GIF playback** with per-frame timing and loop counts
- **Video playback** (mp4, mkv, webm, mov and more) with sound, via libmpv
- **Keyboard-driven** with configurable keybindings
- **Multiple view modes** — single image, slideshow, thumbnails, index/contact sheet, multi-window, list
- **EXIF metadata** display and auto-rotation
- **Image transforms** — zoom, pan, rotate, flip with transparency checkerboard
- **Desktop integration** — set wallpaper, fullscreen, multi-monitor, HiDPI, context menus
- **HTTP/HTTPS** image fetching with local caching
- **File watching** for auto-reload on changes
- **Custom actions** — run programs with format string expansion
- **Info command overlay** — `--info CMD` shows a command's output for each file, like feh

## Installation

```powershell
cargo install --path .
# Or build without installing:
cargo build --release
```

The release binary is `target\release\fehrust.exe`.

For end-user installation, download the `fehrust-*-windows-x86_64-setup.exe` installer, or
`fehrust-*-windows-arm64-setup.exe` for a Windows on ARM PC, from
the [GitHub Releases](https://github.com/rgathub/fehrust/releases) page. It installs fehrust
per-user, adds its install directory to the user `PATH`, and adds fehrust to the Windows
Open With menu of the image and video formats it supports. It does not make itself the
default app for any of them; the uninstaller removes these entries again. Open a new terminal after installation for the
updated `PATH` to take effect.

Releases after 1.1.0 come with signed build provenance, which shows that a file was built by this
repository's release workflow. To check a download with the [GitHub CLI](https://cli.github.com/), put in
the version you downloaded:

```powershell
$version = "1.3.2"
gh attestation verify "fehrust-$version-windows-x86_64-setup.exe" --repo rgathub/fehrust --signer-workflow rgathub/fehrust/.github/workflows/release.yml --source-ref "refs/tags/v$version"
```

For the ZIP, use `"fehrust-v$version-windows-x86_64.zip"` as the file name. For ARM64, replace `x86_64` with `arm64`.

This is not a Windows code signature, so SmartScreen may still warn about the installer.

## Requirements

- Windows with the Windows Imaging Component (WIC) codecs needed for the image formats you want to open
- Windows x86_64, or Windows 11 on ARM64, for the released binaries
- Rust stable toolchain 1.88 or newer (edition 2024) for building from source
- To build for ARM64 (`aarch64-pc-windows-msvc`): the Visual Studio ARM64 C++ tools and
  "C++ Clang Compiler for Windows" (`clang-cl`), which the TLS library needs

fehrust currently supports Windows only. The release workflow produces x86_64
and ARM64 binaries, each built and tested on its own architecture; other
architectures and operating systems are not supported.

## Usage

```
fehrust [OPTIONS] [FILES/DIRECTORIES...]
```

### Examples

```bash
# View a single image
fehrust photo.jpg

# View all images in a directory
fehrust C:\Photos

# Recursive slideshow with 3-second delay
fehrust -r -D 3 C:\Photos

# Fullscreen, scale down large images
fehrust -F -. photo.jpg

# Thumbnail grid mode
fehrust -t C:\Photos

# Open each image in its own window
fehrust --multiwindow *.jpg
# Remote URLs open placeholder windows and load asynchronously.

# List image info without opening a window
fehrust -L C:\Photos

# Set wallpaper (fill mode)
fehrust --wallpaper-mode fill photo.jpg
# Then press 'w' in the viewer

# Sort by file size, reversed
fehrust -S size -n C:\Photos

# Filter by dimensions
fehrust --min-dimension 1920x1080 C:\Photos

# Custom actions on numeric keys
fehrust --action1 "explorer /select,%f" --action2 "mspaint %f" C:\Photos

# Load images from a URL
fehrust https://example.com/image.jpg

# Watch for file changes and auto-reload
fehrust --auto-reload C:\Screenshots

# Start a fullscreen slideshow
fehrust -F -D 10 'C:\Photos'
```

## Keyboard Shortcuts

### Navigation

| Key | Action |
|-----|--------|
| `Space` / `→` | Next image |
| `Backspace` / `←` | Previous image |
| `Home` | First image |
| `End` | Last image |
| `PgUp` | Jump forward 5 images |
| `PgDn` | Jump back 5 images |

### Zoom & Pan

| Key | Action |
|-----|--------|
| `+` / Numpad `+` | Zoom in |
| `-` / Numpad `-` | Zoom out |
| `*` | Fit to window |
| `0` | Actual size (100%) |
| `↑` / `↓` | Scroll up / down |
| Mouse drag | Pan image |
| `Ctrl` + Scroll wheel | Zoom in/out |

### Transforms

| Key | Action |
|-----|--------|
| `>` (`.`) | Rotate clockwise 90° |
| `<` (`,`) | Rotate counter-clockwise 90° |
| `\` | Flip horizontal |
| `/` | Flip vertical |
| `Ctrl+Shift+>` | Rotate CW and save (lossless for JPEGs with EXIF orientation) |
| `Ctrl+Shift+<` | Rotate CCW and save (lossless for JPEGs with EXIF orientation) |

### Display

| Key | Action |
|-----|--------|
| `d` | Toggle filename overlay |
| `i` | Toggle info overlay (EXIF, dimensions, etc.), shown at the bottom left above the filename bar |
| `x` / `F11` | Toggle fullscreen |

### Modes

| Key | Action |
|-----|--------|
| `z` | Enter zoom mode (drag to zoom) |
| `r` | Enter rotate mode (drag to rotate) |
| `Escape` | Exit current mode / quit |

### Actions

| Key | Action |
|-----|--------|
| `p` | Pause/resume video or slideshow |
| `[` / `]` | Seek video back / forward 5 seconds |
| `u` | Mute/unmute video |
| `s` | Save a copy of the current image as `<name>_copy.<ext>` (`_copy2`, … if taken; never overwrites) |
| `w` | Set current image as desktop wallpaper |
| `Del` | Remove image from list (not from disk) |
| `e` | Delete the current file: to the Recycle Bin where possible. On a network share (no Recycle Bin) it is deleted permanently without a prompt; on a local drive Windows asks first if the file can't go to the Recycle Bin |
| `Shift+Del` | Same as `e`: delete the current file from disk (to the Recycle Bin where possible) |
| `m` | Move current image to the `--move` directory |
| `Enter` | Execute default action (`--action`) |
| `1`–`9` | Execute custom action (`--action1` through `--action9`) |
| `q` | Quit |

### Thumbnail and index mode

| Key | Action |
|-----|--------|
| `←` / `→` | Select previous / next thumbnail |
| `↑` / `↓` | Select the thumbnail one row up / down |
| `Home` | Select the first thumbnail and scroll to the top |
| `End` | Select the last thumbnail |
| `Enter` | Open the selected image in the normal viewer |
| `Escape` / `q` | Quit |

### Mouse

| Input | Action |
|-------|--------|
| Scroll wheel | Next / previous image |
| `Ctrl` + Scroll | Zoom in / out |
| Left-click drag | Pan image |
| Right-click | Context menu |
| Double-click (thumbnails) | Open image in viewer |

All keybindings are configurable with `--key-binding "key action"`.

## Video playback

Video files (mp4, m4v, mov, mkv, webm, avi, wmv, flv, mpg, mpeg, ts, m2ts, 3gp) appear in
the file list and play in the main window with sound. Use `p` to pause, `[` / `]` to seek
5 seconds, and `u` to mute.

Playback uses `libmpv-2.dll`, which must sit next to `fehrust.exe`. Release packages and the
installer include it (see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)); it is built from
source by `.github/workflows/libmpv.yml` using `third_party/libmpv/`. Without it fehrust still
shows images and reports `Video playback needs libmpv-2.dll next to fehrust.exe` for videos.
You may replace it with your own libmpv build. Video playback is not available in
multi-window mode.

## Command-Line Options

### Display

| Flag | Description |
|------|-------------|
| `-F`, `--fullscreen` | Start in fullscreen mode |
| `-.`, `--scale-down` | Scale down images larger than the window |
| `-g`, `--geometry WxH+X+Y` | Set window size and position |
| `-x`, `--borderless` | Borderless window |
| `-d`, `--draw-filename` | Show filename overlay |
| `--draw-info` | Show info overlay on start |
| `--info CMD` | Run `CMD` through `cmd` for each file and show its output (first 10 lines) in the info overlay, like feh. The image waits for the command; a command still running after 5 seconds is stopped. Implies `--draw-info`; `i` toggles it |
| `-Y`, `--hide-pointer` | Hide mouse cursor |
| `--zoom LEVEL` | Default zoom (percent, "max", or "fill") |
| `-^`, `--title FORMAT` | Window title format string |

### File Selection

| Flag | Description |
|------|-------------|
| `-r`, `--recursive` | Recurse into directories. Every subfolder is scanned before the first image is shown ("Scanning… N files found" meanwhile), so sorting, `-z` shuffling, `--start-at` and the slideshow cover all files |
| `-S`, `--sort MODE` | Sort: name, filename, dirname, mtime, size, width, height, pixels, format, none |
| `-n`, `--reverse` | Reverse sort order |
| `-z`, `--randomize` | Randomize file list |
| `--filelist FILE` | Load file paths from a text file (one per line; UTF-8 or UTF-16 with a byte-order mark) |
| `--filelist-save FILE` | Save collected file list to a text file |
| `--start-at FILE` | Start at a specific file |
| `--min-dimension WxH` | Only show images at least this large |
| `--max-dimension WxH` | Only show images at most this large |
| `--move DIRECTORY` | Set the destination directory used by the `m` shortcut; creates it if needed |

### Modes

| Flag | Description |
|------|-------------|
| `-D`, `--slideshow-delay SEC` | Slideshow auto-advance interval |
| `--on-last-slide ACTION` | Behavior on last slide: resume, quit, hold |
| `-t`, `--thumbnails` | Thumbnail grid mode |
| `--index` | Contact sheet / index mode |
| `--multiwindow` | Open each image in a separate window |
| `-L`, `--list` | Print file info to stdout and exit |
| `--list-format FORMAT` | Format used by `--list` (default: `%f\t%wx%h\t%s`) |
| `--customlist FORMAT` | Print custom-formatted file info and exit |
| `--loadable` | Print paths of loadable images and exit |
| `--unloadable` | Print paths of unloadable images and exit |

### Actions & Integration

| Flag | Description |
|------|-------------|
| `--action CMD` | Default action on Enter (supports `%f`, `%n`, `%u`, `%l`) |
| `--action1`–`--action9 CMD` | Custom actions on keys 1–9 |
| `--wallpaper-mode MODE` | Wallpaper style: center, fill, fit, stretch, tile, span |
| `--auto-reload` | Watch files for changes and auto-reload |
| `--caption-path DIR` | Load caption text from `DIR/{stem}.txt` sidecar files |
| `--key-binding "KEY ACTION"` | Override a keybinding (repeatable) |

### Output Control

| Flag | Description |
|------|-------------|
| `-q`, `--quiet` | Suppress non-error output |
| `--verbose` | Verbose output |
| `--performance-metrics` | Log image loading, network, discovery, and rendering timings, plus each key, slideshow tick, delete and image shown (with time since start), to stderr and append them to `perf.log` |

## Format Strings

`--title`, `--list-format`, `--customlist`, and `--info` support these format
specifiers:

| Specifier | Expands to |
|-----------|------------|
| `%f` | Full file path |
| `%n` | File name only |
| `%F` | Full file path in double quotes |
| `%N` | File name in double quotes |
| `%u` | Current index (1-based) |
| `%l` | Total file count |
| `%w` | Image width (pixels) |
| `%h` | Image height (pixels) |
| `%z` | Current zoom level |
| `%s` | File size (bytes) |
| `%v` | fehrust version |
| `%a` | Playing/paused status |
| `%%` | A literal `%` |

In `--title`, `--list-format` and `--customlist`, `\n` is a line break; `--info` commands keep
backslashes as written.

In `--info` commands, `%f`, `%n`, `%F` and `%N` all reach the command as one
quoted argument, whether or not the template puts them in quotes, so
characters such as `&`, `|` or `%NAME%` in a file name are never run or
expanded by `cmd`.

Custom actions use a smaller expansion set: `%f` (full path), `%n` (file
name), `%u` (1-based index), `%l` (total count), and `%%` (literal percent).
The command is split into arguments before expansion, so a file name with
spaces stays one argument; use double quotes to group words, such as a
program path with spaces.

Actions start a program directly, not through a shell, so commands built into
`cmd` such as `copy` don't work. Avoid passing `%f` or `%n` to `cmd /c` or
`powershell -Command`: those read the file name again as part of the command, so
a file with a crafted name could run commands of its own.

## Architecture

```
src/
├── main.rs           Entry point, CLI parsing, mode dispatch
├── animation.rs      GIF frame compositing and playback timing
├── app.rs            Application state, message loop orchestrator
├── app/              AppState split by concern: loading (decode, --info, -r scan),
│                     navigation, rendering, modes, file operations, animation,
│                     video, info
├── window.rs         Win32 window creation, WndProc, fullscreen, DPI
├── renderer.rs       Direct2D rendering pipeline, text overlays
├── image_loader.rs   WIC image loading, saving, format conversion
├── filelist.rs       File collection, sorting, filtering, navigation
├── input.rs          Keyboard and mouse event handling
├── keybindings.rs    Configurable key→action mapping
├── menu.rs           Win32 context menu
├── thumbnail.rs      Thumbnail/index grid view
├── overlay.rs        Info overlay text construction
├── paths.rs          Path conversions for Win32 calls
├── exif.rs           EXIF metadata reading (kamadak-exif)
├── format.rs         Format string (%f, %u, etc.) expansion
├── transforms.rs     Zoom/pan math helpers
├── wallpaper.rs      Desktop wallpaper setting via Win32 registry + API
├── actions.rs        Custom action execution
├── info_command.rs   --info command runner (cmd, job object, timeout, output cap)
├── metrics.rs        --performance-metrics timing log
├── video/            libmpv playback: DLL loading (ffi), player, zoom/rotate view
├── filewatcher.rs    Directory change notification (Win32)
├── http.rs           HTTP/HTTPS image fetching with temp-file caching
├── jpeg_rotate.rs    Rotate-and-save (EXIF orientation or WIC re-encode)
├── slideshow.rs      Placeholder for future slideshow logic (timer: app/navigation.rs)
└── config.rs         CLI options (clap), enums, geometry parsing
```

### Technology Stack

| Component | Technology |
|-----------|-----------|
| Windowing | Win32 API (`CreateWindowExW`, message loop) |
| Rendering | Direct2D (hardware-accelerated) |
| Image decoding | Windows Imaging Component (WIC) |
| Text rendering | DirectWrite |
| EXIF | `kamadak-exif` crate |
| CLI parsing | `clap` (derive) |
| HTTP | `ureq` |
| Directory walk | `walkdir` |
| Natural sorting | `natord` |

## Development and Testing

[ARCHITECTURE.md](ARCHITECTURE.md) explains how the code fits together: the UI thread and its workers, the file list, rendering, video and the security-sensitive command paths.

Run these commands from the repository root on Windows:

```powershell
# Check formatting
cargo fmt -- --check

# Run lint checks (as CI does)
cargo clippy --all-targets -- -D warnings

# Run the complete test suite
cargo test

# Generate a local coverage summary (requires cargo-llvm-cov)
cargo llvm-cov --all-features --workspace --summary-only

# Build the optimized executable
cargo build --release
```

The CLI tests (`tests/cli_test.rs`) cover help, version, list, and
`--customlist` modes. The `image_loader_test` integration test exercises the
CLI `--loadable` path with a small fixture and verifies fixture handling; run
it on its own with:

```powershell
cargo test --test image_loader_test
```

`ui_smoke_test` opens a real window. It is skipped under coverage runs
(`cargo llvm-cov`), where it is marked ignored.

The libmpv video playback tests are unit tests in `src/video/player.rs` and are
marked ignored because they need `libmpv-2.dll`. Point `FEHRUST_MPV_DIR` at the
folder holding the DLL and run the ignored tests:

```powershell
$env:FEHRUST_MPV_DIR = "C:\path\to\mpv"
cargo test video:: -- --ignored
```

Plain `cargo test -- --ignored` also runs the other ignored tests, one of which
puts a temporary file in the real Recycle Bin.

CI also generates and uploads an LCOV coverage artifact for every pull request
and every push to `main`. Install `cargo-llvm-cov` with
`cargo install cargo-llvm-cov` to reproduce the coverage summary locally.

## Compared to feh

fehrust is a Windows-native reimplementation of feh's core functionality. Key differences:

| | feh | fehrust |
|-|-----|---------|
| Platform | Linux/X11 | Windows |
| Rendering | Imlib2 (software) | Direct2D (GPU) |
| Image loading | Imlib2 | WIC (extensible codecs) |
| Language | C | Rust |
| Windowing | X11/Xlib | Win32 API |
| HTTP | libcurl | ureq |
| EXIF | libexif | kamadak-exif |
| Config file | `~/.config/feh/` | CLI flags only |

### Not ported

- X11-specific features (embedded windows, Enlightenment IPC)
- POSIX signals (`SIGUSR1`/`SIGUSR2`)
- `~/.fehbg` script (Windows wallpaper is persistent natively)
- Raw terminal/stdin control

## License and project policies

fehrust is licensed under the [MIT License](LICENSE). See
[CONTRIBUTING.md](CONTRIBUTING.md) for development and pull request guidance,
[SECURITY.md](SECURITY.md) for vulnerability reports, and
[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) for community expectations.

## Release Process

Releases are Windows x86_64 and ARM64 GitHub Releases created by `.github/workflows/release.yml`.

1. Make sure `third_party/libmpv.lock` (x86_64) and `third_party/libmpv-arm64.lock` (ARM64) each point at a built libmpv. To produce one, run the manually triggered `libmpv` workflow with that `arch`, then copy the `tag`, `url`, `sha256`, `licenses_url`, `licenses_sha256`, `source_url` and `source_sha256` from its run summary into the matching lock file. The release workflow fails while any of these is still `PENDING…`.
2. Choose the next semantic version, such as `1.0.2`.
3. On a new branch from an up-to-date `main`, update the `version` field in `Cargo.toml`, then run `cargo check` so `Cargo.lock` records the new version.
4. In `CHANGELOG.md`, add a `## [1.0.2] - YYYY-MM-DD` heading below `## [Unreleased]`, so the unreleased entries move under the new version.
5. Run the formatting, lint, build, and test commands from [Development and Testing](#development-and-testing).
6. Commit, push the branch, and open a pull request. `main` is protected, so the change goes in through a pull request once the required CI checks pass:

   ```powershell
   git switch -c release-1.0.2
   git add Cargo.toml Cargo.lock CHANGELOG.md
   git commit -m "Release v1.0.2"
   git push -u origin release-1.0.2
   gh pr create --base main --title "Release v1.0.2"
   ```

7. After the pull request is merged, tag the merge commit on `main` with an annotated `v*` tag and push the tag:

   ```powershell
   git switch main
   git pull --ff-only
   git tag -a v1.0.2 -m "Release v1.0.2"
   git push origin v1.0.2
   ```

Pushing the tag starts the Windows release workflow. On an x86_64 and an ARM64 runner, it runs clippy, builds and tests the project, downloads the libmpv DLL pinned in that architecture's lock file (verifying its SHA-256 and running the video tests against it), packages `fehrust.exe`, `libmpv-2.dll`, `README.md`, `CHANGELOG.md`, `THIRD_PARTY_NOTICES.md`, `LICENSE`, and the `licenses` folder into a versioned Windows ZIP, creates and validates the Inno Setup installer, and, once both architectures pass, signs build provenance for all four files and publishes them with the provenance file (`fehrust-v*.intoto.jsonl`) in a GitHub Release with generated release notes. A last job then uploads the ZIPs and installers to VirusTotal, waits up to 20 minutes for the scans, and adds the detection counts to the release notes with links to the reports. Detections do not fail the job. It needs a VirusTotal API key in the `VT_API_KEY` repository secret; if it fails, the release is still published, and the job can be re-run on its own.
