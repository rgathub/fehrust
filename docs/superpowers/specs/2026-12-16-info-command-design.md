> **Note:** this is the original design from 2026-12-16, kept for history. It may not match the current code.

# feh-style `--info` command — design

## Why
The user runs fehrust as a feh replacement, e.g. a fullscreen slideshow over a
network share, and passes feh's `--info "echo %u %w %h %l %F"`. fehrust has no
such option: after `--` the words become file names and are silently skipped,
so no info appears.

## Goal
`--info "command"` runs the command for each file as it is opened and shows
what it prints in the info overlay corner, like feh.

Non-goals: re-running the command on zoom/pan changes; showing stderr;
any feh option beyond `--info`.

## Approaches
1. **Run through `cmd /C`, in the image-decode worker (chosen).** Shell
   built-ins such as `echo` work; the command runs after the decode, when
   width and height are known, so image and info arrive together.
2. Run the program directly, like action keys do. Rejected: `echo` and other
   built-ins would fail, and that is the user's own example.
3. Run on the UI thread. Rejected: a slow command would freeze the window.

## Behaviour (approved)
- `--info CMD`: run once per opened file. Its output replaces the built-in
  info lines in the overlay. `--info` switches the overlay on; `i` toggles it.
- `%` codes: everything `expand_format` supports, plus **`%F`** (full path in
  double quotes) and **`%N`** (file name in double quotes).
- **Waiting (user's choice):** an image is shown only once the command has
  finished, so image and info appear together. The window stays responsive.
  With a slideshow, the delay starts when the image is shown.
- **Time limit:** a command running longer than 5 s is killed; the image is
  shown without info.
- **Output:** stdout only, at most 10 lines, trailing whitespace trimmed.
  Failure to start, a timeout, or empty output shows nothing.
- **Videos:** the command runs once when the video opens. *Builder's call:*
  playback is not delayed; the info appears over the video when the command
  finishes (`%w`/`%h` are empty for videos).
- No console window flashes (`CREATE_NO_WINDOW`).

## Constraints
- Pass the command line to cmd unescaped (`CommandExt::raw_arg`); Rust's
  normal argument quoting breaks cmd's parsing of quotes.
- A stale result (user moved on) must never show on another file.
