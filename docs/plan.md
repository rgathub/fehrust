# fehrust Project Plan

## Current scope

fehrust is a Windows-only image and video viewer written in Rust. It uses Win32
for windows and input, Direct2D and DirectWrite for rendering, Windows Imaging
Component (WIC) for image decoding, and libmpv for video. Released binaries target
Windows x86_64 and ARM64.

The project intentionally does not provide a cross-platform GUI abstraction.
Features that depend on X11, POSIX signals, terminal control, or feh's
`~/.fehbg` script are out of scope for the Windows port.

## Current architecture

| Area | Implementation |
|------|----------------|
| CLI parsing | `clap` derive |
| Window and message loop | Win32 through `windows` |
| Rendering and text | Direct2D and DirectWrite |
| Image decoding and saving | WIC through `windows` |
| Video playback | libmpv, loaded at run time |
| EXIF metadata | `kamadak-exif` |
| HTTP image loading | synchronous `ureq`, cached in a temporary directory |
| Directory traversal | `walkdir` |
| Natural sorting | `natord` |
| File watching | Win32 `FindFirstChangeNotificationW` |
| Installer | Inno Setup per-user installer |

[ARCHITECTURE.md](../ARCHITECTURE.md) describes the modules and how they fit
together. The implementation is currently organized around:

- CLI and early-exit modes in `config.rs` and `app/modes.rs`; application
  state is in `app.rs`, with its methods split by concern under `app/`.
- File discovery, sorting, filtering, navigation, and file-list persistence
  in `filelist.rs`.
- WIC loading/saving in `image_loader.rs`.
- Win32 windowing and event dispatch in `window.rs` and `input.rs`.
- Direct2D rendering in `renderer.rs`.
- Thumbnail/index rendering in `thumbnail.rs`.
- Video playback in `video/`, and `--info` commands in `info_command.rs`.
- Wallpaper, file watching, menus, actions, and JPEG rotation in their
  respective modules.

## Implemented capabilities

The current release includes:

- Single-image, slideshow, thumbnail, index, multi-window, and list modes.
- Recursive discovery, sorting, randomization, dimension filtering, and
  file-list load/save.
- Video playback with sound, and animated GIFs.
- Zoom, pan, rotate, flip, fullscreen, borderless, HiDPI, and overlays.
- EXIF display and orientation handling.
- Wallpaper integration and supported image file associations.
- HTTP/HTTPS image loading, temporary caching, and file auto-reload.
- `--info` command output in the info overlay.
- Custom actions, image save, deletion, moving, and lossless JPEG rotation.

The authoritative user-facing option and shortcut reference is
[README.md](../README.md); this document is not a second CLI specification.

## Prioritized enhancement backlog

This is the actionable task list for the next development cycles. Tasks are
ordered by risk and user impact; security and performance work comes before
feature expansion. Each item includes a definition of done so progress can be
reviewed consistently.

### P0 — security and data integrity

- [ ] **Make remote-image caching transactional.** Downloads already go to a
  temporary file that is renamed into the cache, with a size limit. Still to do:
  validate the completed file before the rename, reject truncated or invalid
  cached entries, and add tests for interrupted downloads, response-size limits,
  redirects, and invalid content.
- [ ] **Bound image decoding resources.** The main view already rejects
  images over 100 megapixels or 512 MB decoded, and shows an animated GIF that
  would decode to more than 512 MB as a still image. Still to do: apply the
  limits to thumbnails, `--loadable` and `--unloadable`, and make them
  configurable.
- [ ] **Make destructive file operations recoverable.** Deletes already use the
  Recycle Bin where possible, and Windows asks before a permanent delete on a
  local drive (network shares have no Recycle Bin and delete without asking).
  Moves never overwrite, and a cross-volume move removes its copy if the original
  can't be deleted. Still to do: test permission failures, read-only files, and
  partial failures.
- [ ] **Harden custom action execution.** fehrust already starts the program
  without a shell and splits the command into arguments before file names are
  filled in, with tests for quoted arguments and names with spaces. The README
  warns about actions that start a shell themselves. Still to do: test empty
  substitutions and file names with shell metacharacters.
- [ ] **Close file-watcher lifecycles.** Watcher threads are already stopped and
  joined, and their notification handles closed, with a test for stopping one.
  Still to do: test rapid window open/close cycles.
- [ ] **Harden release supply-chain controls.** Workflow permissions are already
  least-privilege, third-party actions are pinned to commits, and releases have
  signed build provenance. Still to do: publish SHA-256 checksums and an SBOM.

### P1 — performance and responsiveness

- [x] **Move network work off the UI thread.** Fetch remote images
  asynchronously with cancellation, progress, connection/read timeouts, and
  bounded concurrency. The window must remain responsive while a URL loads.
- [x] **Move large-image decoding off the UI thread.** Decode on a worker,
  cancel stale requests when navigation changes, and publish results only if
  they still match the selected file.
- [x] **Use bounded thumbnail decoding and eviction.** Decode thumbnails at
  their display size where WIC permits, cap the Direct2D bitmap cache, and
  evict least-recently-used entries when memory or item limits are reached.
- [x] **Reduce repeated rendering allocations.** Cache the DirectWrite factory
  and reusable Direct2D brushes; recreate device-dependent resources after a
  device-loss event and restore the current bitmap.
- [x] **Make directory discovery incremental.** Avoid blocking startup on very
  large recursive trees, expose progress/cancellation, and define symlink
  traversal behavior to prevent accidental scans outside the requested tree.
- [x] **Improve file-watcher relevance.** Re-arm watching when navigation
  enters another directory and debounce bursts of filesystem notifications
  before reloading.

### P2 — reliability and test coverage

- [ ] **Add integration coverage for failure paths.** Cover malformed and
  oversized images, all HTTP error classes, cache recovery, watcher events,
  delete/move failures, file-list parsing, and installer upgrade/uninstall
  behavior.
- [ ] **Add WIC format and metadata fixtures.** Include representative formats
  and EXIF orientations supported by the extension filter, and verify that
  unsupported or multi-frame images fail or degrade predictably.
- [ ] **Add GUI smoke tests.** CI already tests window creation, resizing and
  clean shutdown. Still to do: navigation, HiDPI, slideshow shutdown, thumbnail
  scrolling, multi-window mode, and device-loss recovery.
- [x] **Set coverage and regression gates.** CI fails below 55% line coverage;
  the baseline and what it covers are in the [test plan](test-plan.md).

### P3 — user experience and maintainability

- [ ] **Persist user preferences safely.** Add an explicit configuration
  location and schema/version migration for window state, keybindings,
  slideshow settings, and non-sensitive preferences.
- [ ] **Add navigation aids.** Support recent files, search/filtering, drag and
  drop, and clearer empty/error states without disrupting keyboard workflows.
- [ ] **Improve accessibility and discoverability.** Provide visible shortcut
  hints, high-contrast-friendly overlays, scalable text, and screen-reader
  labels where Win32 controls are exposed.
- [ ] **Expand supported image handling.** Detect formats using WIC capability
  or decode probing rather than relying only on a fixed extension list, and
  define behavior for animated formats other than GIF.

Tasks should be moved to the changelog and README only after they are
implemented and verified; this section is intentionally the source of truth
for unfinished work.
