# Maintaining the local branch

Keep two active branches:

- `main` is an exact copy of `origin/main`, the upstream `derSobi/Reoling`
  repository. Do not add local features here.
- `local-features` contains the complete everyday build. Keep changes in
  focused commits with a description of their behaviour and validation.

`fork` points to `simbesh/Reoling`. The old `feat/local-camera-layouts` and
`feat/mouse-wheel-video-zoom` branches are historical references, not
parallel development branches. The `local-before-feature-split-2026-10-31`
tag preserves the complete source before reorganising its commits.

## Local feature inventory

The original local feature series was built on upstream `02904e8` after
zoom PR #2 merged. On 2026-12-05 it was integrated with upstream `c5e550e`
(Reoling 1.0.7, including the latest keyring and Mint-Y fixes).

Upstream rewrote its entire history. This integration uses `02904e8` as
the three-way content baseline and records the real `origin/main` head as
the merge's second parent. Future upstream updates can merge normally.
The local `main` branch now tracks that rewritten upstream history.

Recovery points:

- `local-before-upstream-1.0.7-2026-12-05`: all local work immediately before
  integration, including the previously uncommitted playback changes.
- `upstream-before-history-rewrite-2026-12-05`: the previous upstream baseline.

The feature commits below remain in history. The older event-badge UI was
subsequently replaced by the carousel; event-band clicks retain the lead-in.

| Commit | Feature | Main code |
| --- | --- | --- |
| `99a393e` | Camera layouts, saved presets and accurate streaming status | `multi_view.rs`, `main_window.rs`, `sidebar.rs` |
| `8dae8b4` | Live motion and smart-detection icons | `protocol/bc/alarm.rs`, `client.rs`, `detections.rs`, sidebar and connection wiring |
| `4c25569` | One live workspace, selected-camera controls, drag swaps and stream-preserving transitions | `multi_view.rs`, `main_window.rs`, `video_view.rs`, `audio.rs` |
| `107445b` | Preserve zoom and pan across Main/Sub changes | `zoom_picture.rs`, `video_view.rs` |
| `3441814` | Full-frame camera tiles with hover controls | `multi_view.rs`, `main_window.rs` |
| `58351c6` | Raised event badges, crowded-event chooser and five-second lead-in | `playback_timeline.rs`, `playback_page.rs` |
| `aad323f` | Main-quality playback at the latest event or recording | `playback_page.rs`, `playback_timeline.rs` |
| `f3cbb0a` | Recording metadata fallback for unsupported event searches | `client/replay.rs`, `client.rs`, recording fixtures |
| `fd73423` | Combine coincident detection types while preserving filtered timings | `playback_page.rs` |
| `37a3d72` | Event-thumbnail carousel, clip scrubbing, video play/pause, compact volume controls, pan/drop behavior, focus-aware live timeouts, download fixes | playback UI, `event_thumbnails.rs`, `clip_scrubber.rs`, `volume_control.rs`, client and transport |

The integration retains upstream's UID verification and LAN/VPN connection
race for tile streams and thumbnail sessions. Camera-setting reads and writes
use the selected tile's connection, including numbered replies and save results.
Diagnostic live-request trials are offered for the selected refused tile;
selection changes, Stop, leaving Live View and disabling diagnostics cancel
them. Missing-codec errors stay visible, and the stream selector remains usable
after failure. A warmed pipeline handoff transfers its error watch and keeps
zoom/pan while reconnecting the paintable's redraw handlers.

The commits have dependencies. For example, playback badges reuse the
live-detection icon drawing, and the unified live workspace extends the
layout implementation. A separate commit is useful for reviewing or
reverting a feature, but does not guarantee it can be cherry-picked alone.

## Bring in upstream changes

Start with a clean working tree. Commit unfinished local work before
switching branches.

```bash
git fetch origin
git switch main
git merge --ff-only origin/main
git switch local-features
git merge main
scripts/check-local-features.sh
```

Resolve conflicts by comparing both implementations and checking the local
feature inventory. When upstream incorporates a feature, retain its
implementation and any local behaviour still needed, then update this
inventory. Do not blindly keep one side of a conflict.

Use merges for routine updates once this branch is shared. They preserve
existing commit IDs and avoid repeated force-pushes. Keep one maintained
integration branch even when preparing several upstream contributions.

To see what remains local:

```bash
git log --oneline main..local-features
git diff --stat main...local-features
```

To back up the branches to the fork after validation:

```bash
git push fork local-features:local-features
```

The fork's remote `main` still preserves the old upstream history. Do not
force-push it during a routine update. The local `main` follows the rewritten
upstream; `fork/local-features` is the complete maintained build.

## Prepare an upstream contribution

Create `feat/<feature>` from current `main`. Bring over the smallest
complete change, including any required dependencies and tests. Rewrite
or extract coupled changes when needed, rather than sending the whole
`local-features` branch as a PR. Merge the eventual upstream result back
through `main` and reconcile any overlapping local changes.

## Validate and run

`scripts/check-local-features.sh` runs the normal release-mode suite and
twelve GTK checks, each in its own process and temporary config
and data directories. It requires a GTK display, ffmpeg and the GTK
GStreamer sink. The local build uses `target/gst-gtk4`; see the main README
for building dependencies. A larger Rust test-thread stack avoids the
existing large-future stack overflow on this host.

After a source update, rebuild with `cargo build --release --locked`.
On this checkout, `./target/run-local` starts that binary with the saved
camera configuration and keyring while keeping its generated desktop
files separate from the installed AppImage.
The local launcher captures stdout, stderr and GStreamer warnings in
`${XDG_STATE_HOME:-$HOME/.local/state}/reoling/reoling.log`, retaining the
previous session as `reoling.previous.log`. Reopen the app after changing
the launcher to activate logging. Download diagnostics include received
frame counts, writer statistics and the final result.

The README screenshots use real GTK widgets with demo images and events.
Their filenames match the features they illustrate; they are documentation
fixtures, not camera or protocol verification.

## Input regression checks

On Hyprland, a new `wl_pointer` can report an enter position of `(-1, -1)`
for the correct surface. Reject invalid/out-of-bounds compositor positions
and fall back to GTK's tracked pointer position. Accepting that sentinel
broke wheel zoom in both live video and playback after the 1.0.7 merge.
The regression test checks this fallback and preserves valid fresh positions
for fullscreen/resize changes. A native wheel event was also checked on
2026-12-07: before the fix zoom stayed at 1×; afterwards one wheel step reached
1.2×. Rendering tests calling `scroll_at` directly do not verify native input.
