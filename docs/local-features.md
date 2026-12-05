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

The branch was rebuilt on upstream `02904e8` after zoom PR #2 merged.
The source after the nine feature commits is identical to the saved local
build. Each commit includes its feature description.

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
git push fork main:main local-features:local-features
```

## Prepare an upstream contribution

Create `feat/<feature>` from current `main`. Bring over the smallest
complete change, including any required dependencies and tests. Rewrite
or extract coupled changes when needed, rather than sending the whole
`local-features` branch as a PR. Merge the eventual upstream result back
through `main` and reconcile any overlapping local changes.

## Validate and run

`scripts/check-local-features.sh` runs the normal release-mode suite and
eight existing GTK checks, each in its own process and temporary config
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
