# Changelog

## [Unreleased]

### Changed

- The README shows the OpenSSF Baseline badge.

### Security

- Release notes now show how many VirusTotal engines flagged each ZIP and installer, next to the report links.

## [1.3.2] - 2026-12-28

No changes to the program itself.

### Security

- Release notes now link to VirusTotal reports for the ZIPs and installers.

## [1.3.1] - 2026-12-24

No changes to the program itself.

### Changed

- CI fails when `Cargo.lock` is out of date, so it builds and tests the dependency versions that releases use.
- The documentation is up to date with 1.3.0.

## [1.3.0] - 2026-12-22

### Added

- Native Windows on ARM (ARM64) builds: releases include an ARM64 ZIP and installer, with their own libmpv for video. CI builds and tests fehrust on ARM64. ARM64 is experimental: it has not been tried on a physical ARM PC yet.

## [1.2.0] - 2026-12-21

### Security

- Releases now include signed build provenance for the ZIP and the installer. The README shows how to check a download with `gh attestation verify`.

## [1.1.0] - 2026-12-21

### Added

- `ARCHITECTURE.md` describes how fehrust is put together.

### Security

- CI and release workflows: every third-party action is pinned to a full commit SHA, Inno Setup is pinned to 6.7.1, and the CI workflow runs with a read-only token.
- Release and libmpv workflows: building and testing run with a read-only token; publishing moved to a separate job that runs none of the project's code. The release tag reaches scripts through an environment variable.
- `--info`: a file name can no longer run commands or expand `%VAR%` in `cmd`; `%f`, `%n`, `%F` and `%N` are always passed as one quoted argument.
- Custom actions: a file name with spaces can no longer add arguments to the action program; the command is split into arguments before `%f`/`%n` are filled in.

### Fixed

- The release workflow refuses a tag that does not match the `Cargo.toml` version or has no changelog section, runs clippy and `cargo audit`, and checks that the built and the installed program decode images, not only that `--help` runs.
- Deleting from a mapped network drive written in its long-path form (`\\?\Z:\...`) is now recognised as a network delete.
- The README now says plainly that the installer always adds fehrust to the Open With menu for images and videos.
- Photos turned a quarter turn by their EXIF orientation (or by rotating) now fit the window instead of overflowing it.
- `--auto-reload` without `-r` no longer rebuilds the list on every change in the folder: it keeps remote images, the `-z` order, the dimension filters and files removed with the Delete key out, and reloads the image only if it was removed.
- With `-z`, images that arrive later (remote URLs, rescans) are shuffled in ahead of the current image instead of reshuffling the whole list, so Next/Prev no longer repeats or skips images.
- Quitting no longer waits up to two minutes for a stalled download, and finished worker threads are no longer kept for the whole session.
- `--filelist` reads UTF-16 files (Windows PowerShell 5's `>`) and files with a byte-order mark, keeps names that start or end with spaces, and reports a list it cannot read instead of "No image files found".
- `--filelist-save` writes to a temporary file and renames it, so a failed save keeps the old list; names that are not valid Unicode are skipped with a warning instead of written wrongly.
- Delete and move failures are shown on screen. Deleting a file whose path is too long for the Recycle Bin explains why instead of a bare error code.
- Moving to the folder the image is already in is recognised however the folder is spelled (relative path, other letter case).
- Rotate-and-save through a symlink rewrites the linked file and keeps the link; the file's creation time and permissions are kept.
- A video URL with a `#fragment` (such as `clip.mp4#t=5`) is played as a video, not sent to the image decoder.
- A video whose name is not valid Unicode is opened through its short name when the volume has one.
- The mouse wheel no longer reloads (and resets the view of) a one-file list or moves the selection during a `-r` scan; menu zoom keeps to the same limits as the keys.
- An image that decodes but cannot be converted for display now shows an error instead of a blank window.
- The installer no longer turns the user `Path` into a plain string when it adds or removes its folder, which stopped entries such as `%USERPROFILE%\.cargo\bin` from expanding.
- With `-r --auto-reload`, a change in the watched folder no longer leaves the list pointing at a different file than the one shown, so delete and move act on the image on screen.
- In thumbnail mode, the context menu no longer deletes, moves or edits the hidden current image instead of the selected tile; only Fullscreen and Quit are available there.

## [1.0.1] - 2026-12-21

### Added

- Tests for thumbnail grid layout and clicks, wallpaper registry values, remote-cache eviction, network-path and delete-flag detection, and file-list sort modes.

### Fixed

- A delete on a `\\?\UNC\` network path is now treated as a network delete, like `\\server\share`.
- Documentation: minimum Rust version raised to 1.88 (the code uses let-chains); merged duplicate 1.0.0 "Fixed" sections; corrected the testing, architecture, clippy and release-example notes; documented `Shift+Del` and the thumbnail-mode keys.

## [1.0.0] - 2026-12-16

### Added

- The info overlay now sits at the bottom left, above the filename bar, for images and videos; video overlays use the same font and size as images.
- With `-r`, fehrust scans every subfolder before showing the first image ("Scanning… N files found" meanwhile), so the first image, its position and `-z` shuffling cover all files; the slideshow starts when the scan ends.
- `--info CMD` runs a command for each file and shows its output in the info overlay, like feh's `--info`; new `%F` and `%N` codes give the quoted path and name.
- Video playback with sound through libmpv: videos appear in the file list; `p` pauses, `[` / `]` seek 5 seconds, `u` mutes. Releases ship an LGPL `libmpv-2.dll` built by the `libmpv` workflow (see `THIRD_PARTY_NOTICES.md`); not available in multi-window mode.
- Animated GIFs now play, honouring frame delays, transparency, disposal, and loop counts. Animations over 512 MB decoded are shown as a still image.

### Changed

- Delete (`e`) on a network share, which has no Recycle Bin, now deletes the file permanently without Windows asking first; local drives still ask before a permanent delete. The menu item is now "Delete File". The prompt used to let the slideshow move on behind it.
- Updated all Rust dependencies to their latest releases (`windows` 0.101, `walkdir` 3.1, `clap` 4.6.10, `ureq` 3.6, `kamadak-exif` 0.6.2).
- Rotate-and-save is lossless for JPEGs with an EXIF orientation tag (only the tag is rewritten); other files are re-encoded.
- Delete (`e`) now sends the image to the Recycle Bin.
- Remote cache file names use a stable hash.

### Fixed

- Fullscreen and borderless windows now get keyboard focus when they open, so keys work without clicking first.
- Fixed a crash on exit after an image had been displayed.
- Fixed wallpaper Fill and Span modes writing invalid registry values.
- `--move` no longer overwrites a file of the same name in the destination.
- Rotate-and-save now releases the source file before replacing it and cleans up its temp file on failure.
- Rotate-and-save refuses animated GIFs and other multi-frame files instead of discarding every frame but the first.
- Rotate-and-save no longer re-encodes a JPEG whose orientation tag can't be written, keeps EXIF, XMP, and the colour profile of JPEGs it does re-encode, and respects the existing orientation of other formats.
- Save Copy now copies the file itself, so animation, quality, and metadata are kept. It never replaces an existing copy: if `name_copy.ext` exists it saves `name_copy2.ext`, and so on.
- Deleting no longer removes the wrong list entry if the slideshow advances during a prompt.
- `--move` works with paths over 260 characters.
- Deleting or leaving a video no longer flashes the image shown before the video (which may already have been deleted) before the next image appears.
- After a delete (`e`), fehrust keeps keyboard focus; the shell's delete used to hand it to another window, so the next key went elsewhere.
- The transparency checkerboard now rotates and flips with the image instead of staying in the unrotated shape.

## [0.3.0] - 2026-09-26

### Added

- Added asynchronous remote fetching, recursive discovery, and image decoding.
- Added opt-in `--performance-metrics` logging to stderr and `perf.log`.
- Added aggregate file-list and recursive-discovery timings with item counts.
- Added decoded-image pixel and byte limits for memory protection.
- Added a Windows UI smoke test and expanded failure-path coverage.

### Improved

- Improved worker cancellation and shutdown by joining background tasks before window teardown.
- Improved remote cache safety with atomic temporary-file publication.
- Improved multi-window startup by loading remote URLs asynchronously.
- Improved thumbnail cache consistency, recursive discovery deduplication, and asynchronous dimension filtering.

### Fixed

- Prevented stale background workers from posting results after a window is destroyed.
- Prevented recursive auto-reload from traversing large trees on the UI thread.

## [0.2.1] - 2026-09-24

- Added MIT license text and open-source project policies.
- Added contributor, security, and code-of-conduct documentation.
- Added Dependabot updates and a scheduled Cargo dependency audit.
- Installer no longer offers a desktop shortcut and adds its per-user install directory to `PATH`.

## [0.2.0] - 2026-09-24

### Added

- Added a per-user Windows installer with optional desktop shortcuts and image file associations.
- Added CI and release validation for installer installation, launch, registry registration, and uninstall.
- Added `--move DIRECTORY` and the `m` action for moving the current image.
- Added delete and move commands to the application menus and default keybindings.

### Improved

- Added cross-volume move support by falling back to copy-then-delete when Windows cannot rename across drives.
- Added `.jxl` and `.raw` image associations to the installer.
- Reset slideshow timing after manual image navigation and image moves.
- Improved rendering cleanup when replacing the current image.
- Added downloadable Windows installer artifacts to CI and release packaging.

### Fixed

- Installer uninstall now removes Open With registry subkeys instead of leaving stale associations behind.
- Release validation now checks the actual association registry keys after uninstall.
