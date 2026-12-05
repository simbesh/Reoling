# <img src="data/icons/hicolor/512x512/apps/de.dersobi.reoling.png" width="64" valign="middle"> **Reoling**  

An unofficial client for Reolink® devices — cameras, NVRs, and Home Hubs — that connects over Reolink's proprietary "Baichuan" P2P protocol using only a device's UID (no manual IP/port configuration, no cloud account required).

**Website: <https://reoling.eu>**

Reoling is not affiliated with, endorsed by, or sponsored by Reolink. "Reolink" is a trademark of its respective owner.

## Local features

The `local-features` branch contains the additions below. `main` follows
[upstream Reoling](https://github.com/derSobi/Reoling). Mouse-wheel zoom and
drag panning are already upstream through [PR #2](https://github.com/derSobi/Reoling/pull/2).
See [Maintaining the local branch](docs/local-features.md) for the commit
inventory and update workflow.

These screenshots show the app's GTK widgets with demo camera images and
simulated events. Click an image to inspect it at full size.

### Camera layouts and saved presets

Choose a single camera, 2×2, 3×3, a large camera with five smaller tiles,
or a large camera with seven smaller tiles. Assign cameras by dragging from
the sidebar. Each layout remembers its camera order and has its own named
presets.

<p>
  <img src="docs/screenshots/local/live-layouts.png" alt="Large camera with five smaller live tiles and visual layout buttons" width="49%">
  <img src="docs/screenshots/local/nine-camera-layout.png" alt="Nine cameras in the 3 by 3 layout" width="49%">
</p>

The adjacent menu configures layouts and saves, loads or deletes presets.

![Layout configuration and named presets](docs/screenshots/local/layout-presets.png)

### One live workspace, with controls for the selected camera

Click a tile to select it. Its blue border identifies the camera controlled
by the shared audio, snapshot, recording, PTZ and channel controls. Drag
between tiles to swap cameras; the drag preview shows the camera name.

Changing layouts or presets keeps matching cameras streaming, including
when moving to 1×1. Main/Sub changes keep the existing video playing until
the replacement can draw. In large/small layouts, the large tile selects
Main and the smaller tiles select Sub.

![Selected tile with Main/Sub and clear controls](docs/screenshots/local/selected-tile-controls.png)

### Zoom and pan survive quality changes

Switching between Sub and Main preserves the current crop, even when the
resolution changes. Switching to another camera still resets the view.
When dragging a zoomed tile, release inside it to keep the pan. Release over
another tile to swap the cameras while keeping the crop from before the drag.
The same demo crop is shown below, first on Sub and then on Main.

<p>
  <img src="docs/screenshots/local/zoom-sub.png" alt="Zoomed camera crop with Sub quality selected" width="49%">
  <img src="docs/screenshots/local/zoom-main.png" alt="The same zoom and pan position after switching to Main quality" width="49%">
</p>

### Full-frame tiles with hover controls

Video fills the tile without a permanent header row. Hover to reveal the
Main/Sub toggle and clear button over the top-right of the picture.

![Single-camera tile with controls over the video](docs/screenshots/local/single-camera-controls.png)

### Live detection icons

The device list shows motion, person, vehicle, pet/animal and crying icons
from the camera's live alarm messages. Multiple detections can appear
together. Hub/NVR headers summarise their channels, brief detections remain
visible for two seconds, and disconnection clears the affected source.
Availability depends on the camera and its detection settings.

![Live detection icons beside a camera and individual hub channels](docs/screenshots/local/live-detection-icons.png)

### Precise clip scrubbing

Click the playback video to play or pause it.
A full-width seek bar sits over the bottom of the playback video. It covers
the current recording clip, with elapsed time and duration on the right,
such as `0:23 / 0:55`. Click or drag to seek; dragging previews the time
and seeks on release. Arrow keys step by a second, or ten with Shift.
The day timeline remains available for finding recordings across hours.

### Playback event carousel

A horizontally scrolling row shows recorded frames from each event, with
detection icons in the top right. Each card shows the recording's duration
and start time. Clicking a card plays from that clip's start. The selected
card has a blue border and follows playback.

Drag the row to scroll; click a card to play it. Previews fill their image
area, cropping the edges when needed. Only visible previews load, one at a
time, newest first, using a separate recording connection. Previews prefer
the low-resolution sub stream, falling back to Main when necessary. The
connection and recording list are reused while browsing. A camera that
refuses the preview shows "Preview unavailable"; the card still plays the
clip. Loaded previews survive disconnects, and clicking a card reconnects
to play the selected clip. Reconnecting preserves the timeline zoom,
carousel position and cached previews. The bottom panel keeps its height
while footage connects. The event band retains its five-second lead-in, and
clicking the recording band seeks to the exact time.

### Start playback at the newest event

Playback defaults to Main quality and opens the newest recorded day at its
latest matching event, with the five-second lead-in and a one-hour view.
Without events, it starts near the end of the newest recording. A manual
seek, playback action, day change or quality change cancels automatic
positioning.

In this demo, the latest event starts at 10:24:10 and playback starts at
10:24:05.

![Main-stream playback opened five seconds before the latest event](docs/screenshots/local/latest-event-playback.png)

### Event support for cameras with recording-only detections

Cameras that reject the separate event search with code 405 use detection
labels attached to their recording files. These markers cover whole clips,
including pre/post-recording time. Cameras supporting exact event windows
continue to use them. Unlabelled, scheduled and manual recordings do not
become invented detection events.

![Detection markers spanning complete recording clips](docs/screenshots/local/recording-event-fallback.png)

### Combined motion and smart-detection buttons

Overlapping detection types starting within two seconds share one button
with both icons. Separate visits remain separate. Filtering happens before
grouping, so the Person filter keeps the original person-detection timings.
Previous/next-event navigation follows the same displayed groups.

All events, with motion and person combined:

![Combined motion and person event markers](docs/screenshots/local/combined-detection-markers.png)

The same events with the Person filter:

![Person-only event markers with their original timings](docs/screenshots/local/person-event-filter.png)

## Upstream screenshots

<p align="center">
  <img src="docs/screenshots/main-screen.png" alt="Live view of a night camera stream, with the Home Hub Pro and RLN36 NVR devices and the camera controls" width="49%">
  <img src="docs/screenshots/remote.png" alt="The camera remote: pan/tilt, zoom, focus, Calibration, Monitor Point and Preset" width="49%">
</p>
<p align="center">
  <img src="docs/screenshots/live-settings.png" alt="Client Settings, Live View &amp; Playback" width="49%">
  <img src="docs/screenshots/download-settings.png" alt="Client Settings, Download Settings" width="49%">
</p>

## Status

Version **1.0.7**, with installable packages since 1.0.0 (see [Installation](#installation)). Login, live video, PTZ, the camera and device settings pages, and playback with sound, events and downloads work end to end on a real Home Hub, two NVRs, their cameras and two cameras on their own. A device added by UID is reached over whichever path logs in first: directly on the local network (TCP or UDP), at the address saved for it, or over P2P (local, NAT-mapped or relay address). Before a path is used, the device has to report the UID it was added with.

**What the app does today**

- Devices: add by UID or IP, or pick one of the devices found on the local network; each connects at start, with its own name, channels and streams; one password per device, in the desktop keyring.
- Diagnostic Log (Settings, or `reoling --diagnostics`): a connection and video log with UIDs, addresses and names masked, to attach to an issue; see [the guide](docs/DIAGNOSTIC-LOG.md).
- Live view with saved multi-camera layouts, selected-camera controls, stream-preserving swaps, and Main quality by default in the single-camera layout.
- Digital zoom in live view and playback: the wheel zooms at the pointer up to 16×, a left drag pans, a middle click shows the whole picture.
- Sound with a volume control, and Talk from the computer's microphone to the camera.
- Playback per camera: a month calendar, a day timeline to seek and zoom, speeds from 0.25× to 16×, main or sub stream, sound at 1×.
- Events: live detection icons, a playback thumbnail carousel, clip scrubbing, detection filters, and recording-metadata fallback. See the local feature descriptions above.
- Downloads of a time range, up to 15 min or the whole recording, as an MP4 with sound; the device's live video and playback wait meanwhile.
- Camera controls, as each camera reports them: siren, spotlight, and a Camera control window for pan/tilt, zoom/focus and calibration.
- Monitor Point (a home position with Auto Return) and Preset Points, with pictures; go to, add, edit and delete the presets.
- Camera settings: main and sub stream Encoding (resolution, frame rate, bitrate, I-frame interval) can be changed; the other tabs are shown.
- Save and Revert on a Home Hub's cameras for a few Display, Image and Light & sound rows (E1 Outdoor PoE) and noise reduction (RLC-1224A).
- Device settings of a Home Hub, an NVR or a camera on its own, read-only: info, storage, network, time, sound or alerts (Home Hub and NVR), users and maintenance.
- Snapshot (PNG in `~/Pictures/Reoling`) and recording (MKV in `~/Videos/Reoling`, where downloads go too).
- Client Settings: run at startup, the theme (Auto, Light or Dark), Auto Live View, Stretch Mode, System Status, snapshot and recording folders.
- Decoding: Auto tries the integrated GPU first (or the dedicated one), then software; Hardware or Software can be set instead.

Each of these in full: [docs/FEATURES.md](docs/FEATURES.md).

**Not done yet**

- Changing settings beyond Encoding and the Home Hub camera rows above.
- The camera's own optical zoom behind an NVR's sub-channel numbering.
- Several cameras on one Playback page; device-list thumbnails.
- One download at a time per device; no multi-camera or whole-day batch.
- Presets saved before 0.1.13 have no picture until one is taken in Edit.
- Talk is the least tested part; PTZ calibration has no "finished" signal.

**Version history**

- 1.0.7 — after a login the device has to report the UID it was added with before the connection is used. Reoling remembers where a device is on the network and tries that address directly at every start, so a device behind a VPN connects without the relay; on the local network the login then goes only to that address, and a warning asks when another address answers and nothing else connects. "Device settings…" is offered for a camera on its own, and "Remove device" asks first.

The full history, with the date of every version, is in [CHANGELOG.md](CHANGELOG.md).

## Tested devices

Reoling is built and tested on a Home Hub Pro, two RLN36 NVRs and the cameras on them, and on two test cameras on their own. The Hub and the NVRs are added by UID and reached over UDP/P2P: the Hub on its local network and through the relay, the two NVRs through the relay only. The two test cameras are added by UID or by address and reached directly on the local network, or through the relay from another network. [HARDWARE.md](HARDWARE.md) lists the hardware of my setup and what users have confirmed.

| Device | What | Model | Hardware | Firmware |
|---|---|---|---|---|
| Home Hub Pro | the Hub itself | [Reolink Home Hub Pro](https://link.amazon/B0iggw0qc) | BASE_WENNT3NA5 | v3.3.0.605 |
| Home Hub Pro | 2 cameras | [E1 Outdoor PoE](https://link.amazon/B0arDICa7) | IPC_560SD88MP | v3.1.0.5223 |
| Home Hub Pro | 1 camera | [RLC-1224A](https://link.amazon/B058sZruw) | IPC_NT18NA612MP | v3.2.0.6011 |
| RLN36 NVR (1) | the NVR itself | [RLN36](https://link.amazon/B0hJI7fXi) | N5MB01 | v3.6.5.597 |
| RLN36 NVR (1) | 9 cameras | [RLC-1224A](https://link.amazon/B058sZruw) | IPC_523D8128M12MP | v3.1.0.2174 |
| RLN36 NVR (1) | 3 cameras | [RLC-820A](https://link.amazon/B056vgdbJ) | IPC_56064M8MP | v3.1.0.2368 |
| RLN36 NVR (1) | 1 camera | [E1 Outdoor PoE](https://link.amazon/B0arDICa7) | IPC_560SD88MP | v3.1.0.2448 |
| RLN36 NVR (1) | 1 camera | P334 | IPC_NT2NA48MP | v3.1.0.4666 |
| RLN36 NVR (2) | the NVR itself | [RLN36](https://link.amazon/B0hJI7fXi) | N5MB01 | v3.5.0.329 |
| RLN36 NVR (2) | 1 camera | [Reolink Duo 2 PoE](https://link.amazon/B05b3v0Hf) | IPC_529B17B8MP | v3.0.0.1889 |
| RLN36 NVR (2) | 1 camera | [RLC-1224A](https://link.amazon/B058sZruw) | IPC_523D8128M12MP | v3.1.0.2174 |
| RLN36 NVR (2) | 5 cameras | [RLC-820A](https://link.amazon/B056vgdbJ) | IPC_56064M8MP | v3.1.0.1782 |
| RLN36 NVR (2) | 1 camera | P330 | IPC_NT2NA48MP | v3.1.0.4054 |
| RLC-520A (test) | the camera itself | [RLC-520A](https://link.amazon/B0aMs3AqY) | IPC_MS4NA45MP | v3.2.0.5180 |
| RLC-1224A (test) | the camera itself | [RLC-1224A](https://link.amazon/B058sZruw) | IPC_NT19NA412MP | v3.2.0.6389 |

Live view is tested on all three of the Hub's cameras, on the first NVR's RLC-1224A, on the second NVR's Reolink Duo 2 PoE and P330 (main and sub stream, and the P330's extern stream) and on the main and sub stream of one of its RLC-820A, with a switch from the main stream back to the sub stream. Playback, downloads and the settings pages are tested on cameras of the Hub and the first NVR: the Hub's E1 Outdoor PoE and RLC-1224A, the first NVR's RLC-1224A and P334, and the encoding settings also on the first NVR's E1 Outdoor PoE. On the second NVR, the camera settings window was opened on all eight cameras without changing anything (the Info page on all of them, the Display page on the P330); Playback does not list its recordings yet, although the NVR answers the searches. PTZ is tested on the Hub's E1 Outdoor PoE cameras. The first NVR's RLC-820A cameras have no individual tests recorded. None of these cameras runs on a battery, so we have not tested battery or 4G cameras ourselves.

**Reported by users**

- Works: RLC-823S1, on Reoling 1.0.1 ([issue #3](https://github.com/derSobi/Reoling/issues/3)).
- Not working yet: Reolink Go (1st generation, firmware v1.0.213.00) connects and accepts the login, but refuses the live view request for the sub stream with code 400 ([issue #3](https://github.com/derSobi/Reoling/issues/3)).

Other Reolink models may work too, but are untested. If you try one, please open an [issue](https://github.com/derSobi/Reoling/issues) with the model, its firmware and what works or fails (no UID or password).

## How it works

Reoling implements the Baichuan protocol from scratch, in Rust, based on observed wire behavior (see [Protocol](#protocol)). It needs no Reolink cloud account and no other software — you connect directly to a device by its UID, and Reoling resolves the P2P path itself.

A UDP receive task keeps draining the socket and acknowledging packets independently of the video pipeline, and every video frame is pushed straight into GStreamer from the network thread, so a busy GTK main loop never affects playback. GStreamer's `decodebin` picks the decoder, in the order the Decoding setting gives it: by default a hardware decoder on the integrated GPU first, then one on a dedicated GPU, then software.

## Project layout

```text
src/
├── protocol/    Wire protocol only: binary framing, XML, BCEncrypt/AES.
│                No I/O, no async runtime — a pure, testable codec.
├── transport/   P2P/UDP: UID resolution, NAT traversal, relay fallback,
│                the reliable BCUDP connection, and the search for
│                devices on the local network.
├── client.rs    Client/session API: login and live video;
│                `client/replay.rs`: recordings, events, playback and
│                downloads; `client/settings.rs`: the settings pages
│                and their writes.
├── talk.rs      ADPCM encoding for Talk.
├── ui/          GTK4 + GStreamer desktop app (main window, sidebar,
│                dialogs, settings, playback, downloads, video and audio).
└── main.rs      The `reoling` binary.
examples/        Small diagnostic tools (UID probe, media trace analysis).
data/            Icons and the desktop entry.
docs/            FEATURES.md (every feature), the installation, hardware
                 decoding and package-building guides, and the README's
                 screenshots.
scripts/         Packaging: the GTK 4 sink build, the AppImages' tools,
                 builds and container smoke tests, and a rehearsal of
                 the release in a container.
```

Reoling is a Linux-only desktop application.

## Installation

Download a package from the [latest release](https://github.com/derSobi/Reoling/releases/latest). All three are for x86_64 Linux, built on Ubuntu 24.04 LTS so that they run on 24.04 and everything newer.

- **.deb**, for Ubuntu 24.04 LTS or newer, Debian 13 or newer and their derivatives. apt installs it with everything it needs: `sudo apt install ./reoling_*_amd64.deb` (with several in the folder, type the full name). Guide: [docs/INSTALL-DEB.md](docs/INSTALL-DEB.md).
- **AppImage, embed** (`Reoling-<version>-embed-x86_64.AppImage`, about 100 MB), for any other distribution with glibc 2.39 and GLib 2.80 or newer: GTK 4, GStreamer and the decoders are inside. Make it executable, then start it by its full name (`<version>` as in the file's name): `chmod +x Reoling-*-x86_64.AppImage`, then `./Reoling-<version>-embed-x86_64.AppImage`.
- **AppImage, system** (`Reoling-<version>-system-x86_64.AppImage`, about 6 MB), for distributions with GTK 4.14 and GStreamer 1.24 or newer: it takes GTK 4, GStreamer, its plugins and the decoders from the distribution, and where something is missing it says what, and the command that installs it. Started the same way, with `system` in place of `embed`.

Guide for both AppImages, with the install command for each distribution: [docs/INSTALL-APPIMAGE.md](docs/INSTALL-APPIMAGE.md).

All three decode video in hardware where a driver allows it, and in software otherwise: [docs/HARDWARE-DECODING.md](docs/HARDWARE-DECODING.md). To build the packages yourself, and for how the release tests them: [docs/BUILDING-PACKAGES.md](docs/BUILDING-PACKAGES.md).

## Building from source

Requires:

- Rust 1.88+ (edition 2021; required by the locked dependencies)
- GTK4 (`>= 4.6`, Ubuntu 22.04's baseline) with its Wayland backend, and its development headers
- `libwayland-client` 1.20 or newer and its development headers (`libwayland-dev`, which `libgtk-4-dev` pulls in)
- GStreamer, including `gstreamer-app`, the GTK4 paintable sink (`gstreamer1.0-gtk4`, or `scripts/build-gst-gtk4-plugin.sh`, which needs Rust 1.92 or newer, where the distribution has none) and a decoder plugin (`gstreamer1.0-libav` for software decoding; the nvcodec and va plugins from `gstreamer1.0-plugins-bad` for NVIDIA and VA-API hardware decoding)

```bash
cargo build --release
cargo run --release
```

Add a device with the **+** in the device list (its UID, or IP and port), then log in with the device's username and password.

To run the full test suite (protocol codec, transport and session logic — no real hardware required):

```bash
cargo test
```

The video zoom rendering test needs a display and runs separately. The release workflow and Docker validation run it under Xvfb:

```bash
cargo test --bin reoling ui::zoom_picture::tests::widget_renders_and_resets -- --ignored --exact
```

To build the .deb and the AppImages, see [docs/BUILDING-PACKAGES.md](docs/BUILDING-PACKAGES.md).

## License

AGPL-3.0-or-later — see [LICENSE](LICENSE) for the full text and third-party component notices (GTK4, GStreamer, and the Rust crates Reoling depends on).

## Protocol

Reoling's Baichuan implementation is checked against packet captures of the project's own devices and against probes run on them. Third-party licenses are in [LICENSE](LICENSE).
