# <img src="data/icons/hicolor/512x512/apps/de.dersobi.reoling.png" width="64" valign="middle"> **Reoling**  

An unofficial client for Reolink® devices — cameras, NVRs, and Home Hubs —
that connects over Reolink's proprietary "Baichuan" P2P protocol using only
a device's UID (no manual IP/port configuration, no cloud account required).

**Website: <https://reoling.eu>**

Reoling is not affiliated with, endorsed by, or sponsored by Reolink.
"Reolink" is a trademark of its respective owner.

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

More on <https://reoling.eu>.

## Status

Version **1.0.1**, with installable packages since 1.0.0 (see
[Installation](#installation)). Login, live video, PTZ and the camera
controls, the camera and device settings pages, and playback with sound,
event bars and downloads work end to end on real hardware — a Home Hub,
an NVR and their cameras — over UDP/P2P only: Reoling races the device's
local, NAT-mapped and relay addresses at the same time and uses whichever
answers first.

**What the app does today**

- Devices: add by UID or IP; every saved device connects at start and shows
  *Connected* / *Not connected*; one password per device, kept in the desktop
  keyring; the device's own name, channels (with their names) and the streams
  each channel offers (main / extern / sub) are read from the device.
- Live detection icons in the device list: overlapping dots for motion, a
  runner for a person, a car for a vehicle, a paw for pets/animals and a
  crying baby for cry detection. Icons follow the camera's alarm messages
  in Live View; availability depends on the camera and its
  detection settings. Brief events remain visible for two seconds, and
  connection loss clears them. Hub/NVR headers summarise their channels.
- Live view: click a device or one of its channels to load it into the selected
  tile. The single-camera layout defaults to Main stream; fullscreen has a
  control bar that slides in;
  a latency setting (Low / Balanced / Smooth) trades reaction time for
  smoothness over a poor connection.
- Digital video zoom in live view and playback: scroll up over the picture
  to zoom in at the pointer, and down to zoom out, up to 16×. Left-click and
  drag to pan while zoomed in; middle-click restores the whole picture.
  Zoom stays when resizing or entering
  fullscreen or changing live stream quality, and resets when switching
  cameras. It respects Stretch Mode;
  snapshots and recordings still contain the full frame.
- Sound: the stream's audio with a volume control; Talk (microphone to the
  camera, ADPCM).
- Live layouts: choose 1×1, 2×2, 3×3, a large tile with five smaller tiles,
  or a large tile with seven smaller tiles from the Live View toolbar.
  Layout configuration and named presets are in the adjacent menu.
  New grid layouts fill with available cameras in sidebar order.
  Changing layouts or loading presets keeps matching cameras streaming,
  including 1×1, with their current quality and zoom. Only added cameras
  start a new stream; cameras left out of the new layout stop.
  Drag cameras onto tiles to replace them, or drag between tiles to swap.
  Click a tile to select it: its blue border identifies the camera controlled
  by the shared toolbar, and only that tile's audio plays. The top-left tile
  starts selected. Snapshot, recording, stream quality, Stop/Play, camera
  controls and channel navigation apply to that selection.
  Hover a tile for its Main/Sub toggle and clear button. In large/small
  layouts, moving into the large tile selects Main and into a small tile
  selects Sub. Equal-size layouts preserve quality during swaps. Quality
  changes keep the existing video visible until the replacement is ready,
  preserving zoom and pan when the new stream takes over.
  The selected layout and camera order resume on startup, stored in
  `~/.config/reoling/layouts.ini`. Named presets are separate for each layout;
  saving an existing name replaces it. Leaving Live View stops live streams.
  Simultaneous-view capacity depends on the camera or NVR's connection limits.
- Playback (the tab beside Live View): recorded video per camera of a Home
  Hub or NVR, or of a camera added on its own, picked in the sidebar. A
  month calendar marks the days with recordings; the day timeline shows
  them as bands and seeks with a click or the arrow keys (10 s, 60 s with
  Shift), zooms with the wheel or `+`/`-` (Home shows the whole day again)
  and pans with a drag. Play/pause, speeds from 0.25× to 16×, main or sub
  stream, and playback goes on into the next recording by itself. At 1×
  the recording's sound plays in sync with the picture, at the volume set
  for live view; the other speeds are silent. The camera's detections
  are drawn as event bars over the recordings on the day timeline (the
  tooltip names them). Cameras that refuse event searches use the detection
  types attached to recordings instead; these markers cover the full clip,
  including pre/post-recording time. Overlapping detection types starting
  within two seconds share one marker; filtering preserves the original
  timings for the chosen detection type. Raised icon badges connect to each event's time;
  nearby badges spread out, and numbered groups open an event chooser when
  the row is full. Click an event badge or band to play from five
  seconds before the event, clamped to midnight and available footage;
  click the recording band below it to seek to an exact time. A detection
  filter narrows events to any motion,
  person, vehicle, animal, package or line crossing / zone, and
  previous/next-event buttons jump between them. It runs over the same
  UDP P2P connection as live video, which pauses while the tab is open
  and comes back as it was. A Download button saves a chosen time range —
  a start, a length from 30 s to 15 min or the whole recording, main or
  sub stream — as an MP4 with the recording's sound into the recordings
  folder (another folder can be picked there and is remembered); a range
  that crosses into the next recording comes out as one file. The file is
  named after the device, camera, start and length, its range is marked
  on the timeline, and progress shows under the controls with Cancel and
  "Open folder"; the download runs on if the page moves to another day or
  device. While a device downloads, its playback and live video wait.
- Camera controls, shown per channel from what the camera reports: siren,
  spotlight, and — in a separate "Camera control" window, independent of the
  main window — pan/tilt (hold a direction to move) and zoom/focus on its
  main page (read back from the camera after every change, since zooming
  makes it autofocus); Monitor Point and Preset Points are their own pages,
  reached from there and left with "back". Monitor Point: a saved home
  position with its own thumbnail (click it to refresh — a point saved
  from Reoling has none until this is pressed once), Auto Return on/off
  and its timeout in 1-second steps, "Return to Monitor Point", "Reset
  Monitor Point" to save the current position. Presets: a
  thumbnail card per preset (or a plain list, via the toggle), a click
  anywhere on it moves the camera there, Edit (name and picture; click the
  picture to refresh it) and Delete beside it, "refresh all" and "add" on
  top. Every opening of the page re-reads all pictures from the camera,
  one at a time (it breaks on overlapping image requests). Calibration
  disables the panel with a spinner while it
  runs — all confirmed working against real hardware.
- Camera settings (the gear button beside Camera control): the camera's
  product picture, model and firmware, and its video encoding per stream.
  Clear (main) and Fluent (sub) can be changed: resolution, frame rate,
  bitrate and I-frame interval, offered only as the camera itself allows;
  the live picture restarts with the new settings. Balanced (extern) is
  shown as it is. Beside Encoding, read-only tabs show what else the
  camera tells about itself, with the values as the camera reports them:
  Info (model, firmware, UID), Image (brightness, contrast, saturation,
  sharpness, hue, corridor mode, day and night switching, the advanced
  picture settings), Display (date, time and camera name on the picture,
  the watermark), Detection (motion sensitivity and alarm delay, smart
  detection types and object sizes, auto tracking), Light & sound
  (status LED, infrared lights, the spotlight and its schedule, siren
  triggers, sound), Schedules (the weekly recording, email, push, FTP
  and siren schedules, drawn as grids) and Network (address mode, IP,
  mask, gateway, MAC, DNS). Rows a model does not have — binning, auto
  tracking, a status LED, "Pet" instead of "Animal" — are left out, as
  the camera's own ability table says. Reload reads a tab again; the
  tabs are read while the camera's live video runs (press Play first if
  it is stopped) and wait while a download holds the connection. Product
  pictures come from Reolink's own site and are cached; until one loads,
  or for a model without one, a drawing of the device kind (camera, NVR,
  Home Hub) stands in.
- Device settings ("Device settings…" in the card menu of a connected Home
  Hub or NVR): the device's own window, read-only, one tab each. Info
  (model, firmware, UID), Storage (each drive's size and fill level, what
  happens when it is full, recording encryption), Network (address, the
  service ports — HTTP, HTTPS, RTSP, RTMP, ONVIF, UPnP —, DDNS, NTP and,
  on a Hub, the Wi-Fi it offers its cameras), Time (time zone, clock,
  date and time format, daylight saving, NTP), Light & sound on a Hub
  (status LED, notification and alarm volume, alarm pause) or Alerts on
  an NVR (recording, email, push and buzzer per camera), Users (the
  accounts, shared access, login lockout) and Maintenance (auto reboot).
  A tab is read when it is first shown and again on Reload; while a
  download holds the connection it says so and reads once that is over.
- Snapshot (PNG in `~/Pictures/Reoling`) and recording (MKV in
  `~/Videos/Reoling`, where Playback's downloads go too).
- Settings (the "Client Settings" window):
  System Settings (General, Live View & Playback, Alarm), Download Settings,
  Local Record and About. Working: Run at Startup (an XDG autostart entry),
  Theme, System Status (versions, the hardware decoders and the decoders in
  use), Auto Live View, Stretch Mode, decoding (Auto with the integrated or
  the dedicated GPU first / Hardware — with the decoder to use if there are
  several — / Software), latency, and the folders for screenshots and
  recordings. The window's rows Reoling cannot act on yet (client
  update, add devices automatically, lockscreen password, date format,
  language, detection overlays, scrollview time, alarm beep, temporary and
  download folders, local record) are shown greyed out. Colours are the
  active theme's.

**Not done yet**

- Changing the settings on the new pages: only Encoding is editable; the
  camera and device pages are read-only.
- Playback of several cameras at once (one camera per page today), and
  thumbnails: the device list and the recordings show names and times,
  no pictures.
- Optical zoom on cameras behind an NVR's sub-channel numbering.
- Playback: one download at a time per device, and the device's playback
  and live video wait while it runs; no download of several cameras or of
  a whole day at once.
- PTZ calibration has no separate "finished" signal from the camera — the
  app only knows the request was accepted.
- Deleting a PTZ preset sends `delPos` (this project's best guess when it
  was first written, matched only against message counts in a capture; now
  confirmed working against a real camera).
- Talk has been built from this project's packet captures but is the least
  tested part.
- Presets saved by an older Reoling (before 0.1.13) have no picture until
  one is taken in their Edit dialog.

**Version history**

- 1.0.1 — `reoling_1.0.1-1_amd64.deb` and `Reoling-1.0.1-x86_64.AppImage`,
  built as 1.0.0's were.
  - AppImage: it runs on the system's GTK 4 and GStreamer where they are
    at least as new as its own (GTK 4.14, GStreamer 1.24), so a desktop
    theme written for a newer GTK renders in full (on newer Ubuntu
    releases this brings back the Playback calendar's marks for the days
    with recordings), and on its own copies otherwise; a line on stderr
    names the choice, and `REOLING_GTK_STACK=host` or `bundled` forces
    it. On a system with libva but without libva-x11 the software decoders
    and AAC sound work too: the AppImage brings the libva libraries the
    system lacks.
  - Decoding: Auto prefers the integrated GPU's hardware decoder over a
    dedicated card's (1.0.0 took the one GStreamer ranked first, NVDEC
    over VA-API), then software; a second Auto mode, "Auto (dedicated GPU
    first)", prefers the card; an Auto stored by 1.0.0 is the first. System
    Status shows the kind of GPU each hardware decoder runs on, where it
    is known, and the decoders the latest live and recorded streams
    started with.
  - Starting Reoling while it runs brings its open window to the front
    instead of logging in to every device a second time.
  - A device refusing a login for another reason than a wrong password
    no longer makes Reoling forget the saved password, and neither does
    a mistyped password or user name in the login dialog.
  - With Theme set to Auto, the theme is loaded once at start instead of
    three times.

The full history, with the date of every version, is in
[CHANGELOG.md](CHANGELOG.md).

## How it works

Reoling implements the Baichuan protocol from scratch, in Rust, based on
observed wire behavior (see [Protocol](#protocol)). It needs no Reolink
cloud account and no other software — you connect directly to a device by
its UID, and Reoling resolves the P2P path itself.

A UDP receive task keeps draining the socket and acknowledging packets
independently of the video pipeline, and every video frame is pushed
straight into GStreamer from the network thread, so a busy GTK main loop
never affects playback. GStreamer's `decodebin` picks the decoder, in the
order the Decoding setting gives it: by default a hardware decoder on the
integrated GPU first, then one on a dedicated GPU, then software.

## Project layout

```text
src/
├── protocol/    Wire protocol only: binary framing, XML, BCEncrypt/AES.
│                No I/O, no async runtime — a pure, testable codec.
├── transport/   P2P/UDP: UID resolution, NAT traversal, relay fallback,
│                and the reliable BCUDP connection.
├── client.rs    Client/session API: login and live video;
│                `client/replay.rs`: recordings, events, playback and
│                downloads; `client/settings.rs`: the settings pages.
├── talk.rs      ADPCM encoding for Talk.
├── ui/          GTK4 + GStreamer desktop app (main window, sidebar,
│                dialogs, settings, playback, downloads, video and audio).
└── main.rs      The `reoling` binary.
examples/        Small diagnostic tools (UID probe, media trace analysis).
data/            Icons and the desktop entry.
docs/            Screenshots used by this README.
scripts/         Packaging: the GTK 4 sink build, the AppImage tools and
                 build, and a rehearsal of the release in a container.
```

Reoling is a Linux-only desktop application.

## Installation

Every release on GitHub — <https://github.com/derSobi/Reoling/releases> —
carries two packages for x86_64 Linux, both built on Ubuntu 24.04 LTS by
the release workflow (`.github/workflows/release.yml`) so that they run on
24.04 and everything newer:

- **`reoling_1.0.1-1_amd64.deb`** for Ubuntu 24.04 LTS or newer and
  Debian 13 or newer (and derivatives with at least those library
  versions): `sudo apt install ./reoling_1.0.1-1_amd64.deb`. apt
  installs the GTK 4 and GStreamer runtime with it — the base, good and
  bad plugin sets (parsers, muxers, the nvcodec and va hardware decoders),
  the libav software decoders and a PulseAudio, PipeWire or ALSA sink —
  and recommends a VA-API driver (`va-driver-all`, or the one for your
  GPU) for hardware decoding and a keyring (GNOME Keyring or KWallet) for
  the device passwords. Ubuntu 24.04 has no `gstreamer1.0-gtk4` package, so
  the .deb carries GStreamer's GTK 4 paintable sink itself, in
  `/usr/lib/reoling/gstreamer-1.0`, a directory `reoling` adds to its
  plugin registry when it starts. Reoling then appears in the
  applications menu; `reoling --version` prints the installed version.
- **`Reoling-1.0.1-x86_64.AppImage`** for any other distribution with
  glibc 2.39 and GLib 2.80 or newer (Ubuntu 24.04, Fedora 40, Debian 13
  and later): `chmod +x Reoling-1.0.1-x86_64.AppImage` and run it.
  The AppImage mounts itself with FUSE 2 (`libfuse2` or `libfuse2t64`);
  without it, `--appimage-extract-and-run` unpacks it to a
  temporary directory for that run, and `--appimage-extract` unpacks it
  for good. Inside are GTK 4, GStreamer with the parsers, muxers, decoders
  (libav in software; the nvcodec and va plugins for hardware) and sound
  sinks the app uses, its GTK 4 sink, librsvg and the icons it draws. It
  uses the system's GTK 4 and GStreamer instead where they are at least as
  new as its own (GTK 4.14, GStreamer 1.24), so it looks like the
  desktop's other applications with the desktop's own theme, and its
  bundled copies otherwise; a line on stderr says which
  (`reoling: GTK and GStreamer core: host` or `bundled`), and
  `REOLING_GTK_STACK=bundled` or `host` forces the choice. From the system
  it always takes glibc, GLib (whose GIO modules read the desktop's
  settings), Mesa (OpenGL/EGL) or the NVIDIA driver's GL, the X11 or
  Wayland client libraries, fontconfig and the fonts, PulseAudio or
  PipeWire (`pipewire-pulse`) or ALSA for sound, `libva` (the FFmpeg
  libraries behind the software decoders need it too, with `libva-drm` and
  `libva-x11`; any of them the system lacks comes from the AppImage), the
  hardware decoding driver — NVIDIA's `libcuda`/`libnvcuvid` for NVDEC, or
  a VA-API driver for the system's `libva` — and a Secret Service keyring
  (GNOME Keyring, KWallet) for the device passwords. It follows the
  desktop's GTK theme (and with it the accent colour); on the bundled GTK,
  a theme written for a newer GTK may print a few "Theme parser error"
  lines and lose some of its looks. It keeps its own GStreamer registry
  under `~/.cache/reoling`. The first
  time it runs it also gives its own file the Reoling icon in GNOME Files,
  which otherwise shows the bare "executable" icon for an AppImage: it
  copies the Reoling icon into your icon theme (under
  `~/.local/share/icons/hicolor`, for the sizes the system theme lacks)
  and sets it as the file's custom icon — the GIO attribute
  `metadata::custom-icon`, which Files shows at every zoom level and gvfs
  keeps per user and per path; by hand that is
  `gio set <file> metadata::custom-icon file://<icon>`. It also writes the
  file's thumbnail-cache entries under `~/.cache/thumbnails` for the file
  managers and dialogs that read the cache but no custom icon. Both are
  checked at every start, so a replaced file (a new download) or a moved
  one gets its icon back the next time it runs. Other file managers
  (Dolphin among them) may still show the generic icon. Where the .deb is
  not installed, it also writes the per-user desktop entry
  `~/.local/share/applications/de.dersobi.reoling.desktop`, which starts
  the AppImage file: Reoling then appears in the applications menu and the
  dock shows its icon. The entry names the copy started last (a source
  build writes the same entry for itself), and the menu hides it once that
  file is gone. A per-user entry hides the .deb's of the same name, so
  once the .deb is installed, the next start of either package (the menu
  still starts the AppImage until then) removes the entry Reoling wrote,
  and the .deb's takes over. If the AppImage file is deleted before that,
  Reoling is missing from the menu until `reoling` is started once from a
  terminal. That is all it touches, and only for the AppImage file it was
  started from: it installs no thumbnailer and no file type association,
  so nothing of Reoling's runs on other files.

Both packages decode video in hardware where they can: NVDEC
(`nvh264dec`/`nvh265dec`) on an NVIDIA GPU, VA-API (`vah264dec`/
`vah265dec`) on an Intel or AMD one. With Decoding set to Auto (integrated
GPU first), the default, Reoling orders the hardware decoders itself:
those on the integrated GPU first, then those on a GPU whose kind it
cannot tell, then those on a dedicated card, all of them ahead of the
libav software decoders, which take over where no driver is present. Auto
(dedicated GPU first) tries the card first. A GPU counts as dedicated when
switcheroo-control tags it so, or when it is an Intel or NVIDIA GPU behind
a PCI bridge; an Intel GPU at 00:02.0 on the root bus is the integrated
one, and any other GPU is of unknown kind. Settings → Live View &
Playback → Decoding switches to Hardware (with a choice of device when
there are several) or Software; System Status lists the hardware decoders
found (with the kind of GPU, where known), the decoding mode in use and
the decoders the latest live and recorded streams started with. Hardware
on a machine without a usable hardware decoder decodes in software
instead of leaving the picture black, and the Decoding row says so.

The workflow installs the .deb and starts both packages (`--version`, then
20 s on a virtual display) on Ubuntu 24.04, the AppImage there on either
GTK, and the AppImage again in Ubuntu 26.04 and 24.04 containers
(`scripts/smoke-appimage-in-docker.sh`) before it uploads them. To build
them yourself — the sink build needs a current stable Rust, and
`scripts/validate-in-docker.sh --host <output directory>` rehearses the
whole release in an `ubuntu:24.04` container and runs the container tests:

```bash
scripts/build-gst-gtk4-plugin.sh target/gst-gtk4   # the GTK 4 sink, where the distribution has none
cargo install cargo-deb && cargo deb                # target/debian/reoling_1.0.1-1_amd64.deb
scripts/fetch-appimage-tools.sh ~/appimage-tools    # linuxdeploy, its plugins, appimagetool (pinned)
APPIMAGE_TOOLS=~/appimage-tools scripts/build-appimage.sh target/release/reoling dist
```

## Building from source

Requires:

- Rust (edition 2021, `rust-version` 1.75+ — see `Cargo.toml`)
- GTK4 (`>= 4.6`, Ubuntu 22.04's baseline) and its development headers
- GStreamer, including `gstreamer-app`, the GTK4 paintable sink
  (`gstreamer1.0-gtk4`, or `scripts/build-gst-gtk4-plugin.sh` where the
  distribution has none) and a decoder plugin (`gstreamer1.0-libav` for
  software decoding; the nvcodec and va plugins from
  `gstreamer1.0-plugins-bad` for NVIDIA and VA-API hardware decoding)

```bash
cargo build --release
cargo run --release
```

Add a device with the **+** in the device list (its UID, or IP and port),
then log in with the device's username and password.

To run the full test suite (protocol codec, transport and session logic —
no real hardware required):

```bash
cargo test
```

The video zoom rendering test needs a display and runs separately. The
release workflow and Docker validation run it under Xvfb:

```bash
cargo test --bin reoling ui::zoom_picture::tests::widget_renders_and_resets -- --ignored --exact
```

## License

AGPL-3.0-or-later — see [LICENSE](LICENSE) for the full text and
third-party component notices (GTK4, GStreamer, and the Rust crates
Reoling depends on).

## Protocol

Reoling's Baichuan implementation is checked against packet captures of the
project's own devices and against probes run on them. Third-party licenses
are in [LICENSE](LICENSE).
