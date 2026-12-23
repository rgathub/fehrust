# fehrust Test Plan

## Verification commands

Run these commands from the repository root on Windows:

```powershell
cargo fmt -- --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

For line coverage, install `cargo-llvm-cov` and run:

```powershell
cargo install cargo-llvm-cov
cargo llvm-cov --all-features --workspace --summary-only
```

CI measures the same coverage and uploads an LCOV artifact for each pull
request and each push to `main`.

## Current automated coverage

The current suite contains 321 unit tests and 8 integration tests. Seven of the
unit tests are ignored by default: six need `libmpv-2.dll`, and one uses the
real Recycle Bin. CI runs the tests on x86_64 and ARM64.

| Suite | Coverage |
|-------|----------|
| Unit tests in `src/` and sibling `*_tests.rs` modules | Configuration parsing, format and action expansion, `--info` commands, EXIF formatting/orientation, file-list navigation/sorting/persistence, recursive scans, delete/move/save, rotate-and-save, image decoding, GIF animation, video playback and view mapping, remote-image caching, file watching, thumbnail layout, wallpaper values, path conversion, key bindings, overlay formatting, renderer matrix math, and transform math |
| `tests/cli_test.rs` | `--help`, `--version`, list mode, and custom-list mode |
| `tests/image_loader_test.rs` | Windows fixture discovery, fixture metadata, and the CLI `--loadable` path |
| `tests/ui_smoke_test.rs` | Native window creation, visibility, resize handling, and clean shutdown |

The measured baseline on Windows is currently 62.26% line coverage
(4,568 of 7,337 executable lines). CI enforces a minimum of 55% total line
coverage. The extracted sibling test modules are not included in the
production coverage denominator. The uncovered portion is dominated by
Win32/Direct2D windowing, rendering, menus, wallpaper integration, and
interactive input.
The UI smoke test runs in normal CI test runs but is excluded from the
instrumented coverage run because native window teardown is not stable under
LLVM coverage instrumentation.

## Coverage priorities

Future tests should focus on behavior with the highest user or data-loss
impact:

1. Invalid and unsupported image files, including WIC decoding failures.
2. Move, delete, save, and lossless rotation failures and cross-volume cases.
3. HTTP status errors, invalid responses, cache collisions, and interrupted
   downloads.
4. File watcher reload behavior and window lifecycle/error paths.
5. Installer upgrade, rollback, file association, and PATH behavior.

Interactive GUI tests should remain Windows-only and non-destructive. Tests
that modify user files should use temporary directories and explicit fixtures.

Large unit-test groups live in sibling modules such as
`filelist_tests.rs`, `config_tests.rs`, `keybindings_tests.rs`,
`exif_tests.rs`, and `renderer_tests.rs`; smaller test groups remain beside
the implementation they exercise.

The UI smoke test uses the Win32 APIs already required by the application,
rather than a separate automation service. It is intentionally limited to
stable window-lifecycle checks; pixel-level rendering checks should use
dedicated screenshot fixtures because Direct2D content is not exposed as
child UI Automation controls.
