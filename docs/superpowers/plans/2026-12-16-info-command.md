> **Note:** this is the original plan from 2026-12-16, kept for history. It may not match the current code.

# `--info` Command Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** feh-style `--info "command"` whose output is drawn in the info overlay.

**Architecture:** A new `src/info_command.rs` expands `%` codes and runs the
command through `cmd /C` with a timeout. The image decode worker runs it after
decoding and sends the output with the pixels; videos run it on a separate
thread and post a window message.

**Tech Stack:** Rust, `std::process`, `windows` crate, clap.

**Spec:** `docs/superpowers/specs/2026-12-16-info-command-design.md`

## Global Constraints
- Timeout 5 s; at most 10 output lines; stdout only.
- `%F` = `"` + full path + `"`; `%N` = `"` + file name + `"`.
- cmd invoked as `cmd /D /S /C "<expanded>"` via `raw_arg`, flag `CREATE_NO_WINDOW` (0x0800_0000).
- `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test` clean.

## Review Focus
1. Path containing spaces or `&` with `%F` — runs on the right file, no second command.
2. Command that never exits (`ping -n 30 127.0.0.1`) — killed at ~5 s, image still shown.
3. Fast navigation while a slow command runs — old output never shown on the new file.
4. Command not found / non-zero exit with no stdout — no info, no error dialog.
5. Video with `--info` — playback starts immediately; info appears when ready.

---

### Task 1: info_command module and `%F`/`%N`

**Files:** Create `src/info_command.rs`; modify `src/format.rs`, `src/main.rs` (mod).

**Interfaces — Produces:**
- `format::expand_format` gains `%F` and `%N` (quoted path/name).
- `pub const INFO_TIMEOUT: Duration = Duration::from_secs(5);`
- `pub fn run_info_command(command_line: &str, timeout: Duration) -> Option<String>`
  — spawns cmd as in Global Constraints with stdout piped, stderr/stdin null;
  reads stdout on a thread; polls `try_wait`; kills on timeout → `None`;
  returns the first 10 lines joined by `\n`, trimmed; `None` if empty or spawn fails.

- [ ] Tests in `src/format.rs`: `%F` on `C:\a b\c.jpg` → `"C:\a b\c.jpg"`; `%N` → `"c.jpg"`.
- [ ] Tests in `src/info_command.rs`: `echo hello` → `Some("hello")`;
  `echo a&echo b` → `Some("a\nb")`; 12 `echo` lines → 10 lines;
  `exit 1` → `None`; `nosuchcommand_xyz` → `None`;
  `ping -n 30 127.0.0.1 >nul` with 1 s timeout → `None` in under 3 s;
  `echo "C:\a b\c.jpg"` → output contains the quoted path once.
- [ ] Implement, run tests, commit.

### Task 2: wire `--info` into the viewer

**Files:** `src/config.rs`, `src/app.rs`, `src/app/loading.rs`, `src/app/video.rs`,
`src/overlay.rs`, `src/window.rs`, `src/app/navigation.rs`.

**Interfaces — Consumes:** Task 1. **Produces:**
- `Options.info: Option<String>` (`#[arg(long, value_name = "CMD")]`); when set, `draw_info` starts true.
- `AppState.info_output: Option<String>`, cleared in `load_current_image`.
- Image path: the decode worker, when `info` is set and not cancelled, expands
  the format with the decoded width/height and calls `run_info_command`;
  the output travels in the load channel with the result. `process_image_loads`
  stores it and, if a slideshow is running, calls `reset_slideshow_timer`.
- Video path: thread runs the command, sends `(load_id, output)` on a new
  channel and posts `WM_INFO_READY = WM_USER + 6`; handler drops results whose
  load_id is stale, stores output, calls `refresh_video_overlay`.
- `overlay::info_lines`: when `options.info` is set, return `info_output`
  (or empty) instead of the built-in lines.

- [ ] Tests: `Options` parses `--info "echo %u"`, and `draw_info` is true;
  `info_lines` returns the command output when `info` is set; a stale
  `WM_INFO_READY` result (old load id) leaves `info_output` unchanged.
- [ ] Implement, run all checks, commit.

### Task 3: docs and manual check
- [ ] README: document `--info`, `%F`, `%N`, 5 s limit. CHANGELOG: Unreleased entry.
- [ ] Manual: run the release build with
  `--info "echo %u %w %h %l %F"` on a test folder with a space in its path and a video; confirm Review Focus 1–5.
- [ ] Commit.
