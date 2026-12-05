//! Local multi-camera layouts. Each occupied tile owns an independent session.
use super::{
    audio::AudioOutput,
    bridge::{self, DeviceEvent, DeviceLink},
    device_store::Device,
    secrets,
    sidebar::Status,
    video_view::VideoView,
};
use gtk4::{gdk, prelude::*, Box as GtkBox, Orientation};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

// Layout indices are persisted; append new layouts to preserve saved presets.
const NAMES: [&str; 5] = [
    "2×2 equal tiles",
    "Large + five",
    "Large + seven",
    "3×3 equal tiles",
    "1×1 single camera",
];

fn default_profile(layout: usize, index: usize) -> reoling::StreamProfile {
    if matches!(layout, 1 | 2 | 4) && index == 0 {
        reoling::StreamProfile::Main
    } else {
        reoling::StreamProfile::Sub
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Camera {
    pub key: String,
    pub channel: u8,
}
impl Camera {
    fn encode(&self) -> String {
        format!("{}:{}", self.key, self.channel)
    }
    fn decode(s: &str) -> Option<Self> {
        let (key, channel) = s.split_once(':')?;
        if key.is_empty() || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(Self {
            key: key.into(),
            channel: channel.parse().ok()?,
        })
    }
}
// The large tile spans the upper-left square. Small tiles occupy the right
// column followed by the bottom row, in row-major order.
fn cells(layout: usize) -> Vec<(i32, i32, i32, i32)> {
    if layout == 4 { return vec![(0, 0, 1, 1)]; }
    if layout == 0 || layout == 3 {
        let n = if layout == 0 { 2 } else { 3 };
        return (0..n)
            .flat_map(|y| (0..n).map(move |x| (x, y, 1, 1)))
            .collect();
    }
    let n = if layout == 1 { 3 } else { 4 };
    let mut out = vec![(0, 0, n - 1, n - 1)];
    for y in 0..n - 1 {
        out.push((n - 1, y, 1, 1));
    }
    for x in 0..n {
        out.push((x, n - 1, 1, 1));
    }
    out
}

fn layout_button(layout: usize) -> gtk4::ToggleButton {
    let button = gtk4::ToggleButton::new();
    button.set_widget_name(&format!("layout-{layout}"));
    button.set_tooltip_text(Some(NAMES[layout]));
    button.update_property(&[gtk4::accessible::Property::Label(NAMES[layout])]);
    let icon = gtk4::DrawingArea::new();
    icon.set_content_width(36);
    icon.set_content_height(28);
    icon.set_can_target(false);
    icon.set_draw_func(move |area, cr, width, height| {
        let rects = cells(layout);
        let columns = rects.iter().map(|(x, _, w, _)| x + w).max().unwrap_or(1);
        let rows = rects.iter().map(|(_, y, _, h)| y + h).max().unwrap_or(1);
        let dx = f64::from(width) / f64::from(columns);
        let dy = f64::from(height) / f64::from(rows);
        let color = area.style_context().color();
        cr.set_source_rgba(
            color.red().into(),
            color.green().into(),
            color.blue().into(),
            color.alpha().into(),
        );
        for (x, y, w, h) in rects {
            cr.rectangle(
                f64::from(x) * dx + 1.0,
                f64::from(y) * dy + 1.0,
                f64::from(w) * dx - 2.0,
                f64::from(h) * dy - 2.0,
            );
        }
        let _ = cr.fill();
    });
    button.set_child(Some(&icon));
    button
}
#[derive(Clone)]
struct Preset {
    name: String,
    layout: usize,
    slots: Vec<Option<Camera>>,
}
struct Config {
    selected: usize,
    slots: Vec<Vec<Option<Camera>>>,
    configured: [bool; NAMES.len()],
    presets: Vec<Preset>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            selected: 4,
            slots: (0..NAMES.len())
                .map(|i| vec![None; cells(i).len()])
                .collect(),
            configured: [false; NAMES.len()],
            presets: vec![],
        }
    }
}
fn encode_slots(slots: &[Option<Camera>]) -> String {
    slots
        .iter()
        .map(|s| s.as_ref().map_or(String::new(), Camera::encode))
        .collect::<Vec<_>>()
        .join(",")
}
fn decode_slots(s: &str, layout: usize) -> Vec<Option<Camera>> {
    s.split(',')
        .map(Camera::decode)
        .chain(std::iter::repeat(None))
        .take(cells(layout).len())
        .collect()
}
fn path() -> std::path::PathBuf {
    glib::user_config_dir().join("reoling/layouts.ini")
}
impl Config {
    fn load() -> Self {
        let file = glib::KeyFile::new();
        if file
            .load_from_file(path(), glib::KeyFileFlags::NONE)
            .is_err()
        {
            return Self::default();
        }
        Self::from_file(&file)
    }
    fn from_file(file: &glib::KeyFile) -> Self {
        let mut c = Self::default();
        c.selected = file
            .integer("app", "layout")
            .unwrap_or(4)
            .clamp(0, NAMES.len() as i32 - 1) as usize;
        for i in 0..NAMES.len() {
            let group = format!("layout-{i}");
            if let Ok(s) = file.string(&group, "slots") {
                c.slots[i] = decode_slots(&s, i);
                c.configured[i] = true;
            }
        }
        for group in file.groups().iter().filter(|g| g.starts_with("preset-")) {
            let Ok(i) = file.integer(group, "layout") else {
                continue;
            };
            if !(0..NAMES.len() as i32).contains(&i) {
                continue;
            }
            if let (Ok(name), Ok(slots)) = (file.string(group, "name"), file.string(group, "slots"))
            {
                c.presets.push(Preset {
                    name: name.into(),
                    layout: i as usize,
                    slots: decode_slots(&slots, i as usize),
                });
            }
        }
        c
    }
    fn file(&self) -> glib::KeyFile {
        let f = glib::KeyFile::new();
        f.set_integer("app", "layout", self.selected as i32);
        for i in 0..NAMES.len() {
            if self.configured[i] {
                f.set_string(
                    &format!("layout-{i}"),
                    "slots",
                    &encode_slots(&self.slots[i]),
                );
            }
        }
        for (i, p) in self.presets.iter().enumerate() {
            let group = format!("preset-{i}");
            f.set_integer(&group, "layout", p.layout as i32);
            f.set_string(&group, "name", &p.name);
            f.set_string(&group, "slots", &encode_slots(&p.slots));
        }
        f
    }
    fn save(&self) -> Result<(), String> {
        let path = path();
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("ini.tmp");
        std::fs::write(&tmp, self.file().to_data()).map_err(|e| e.to_string())?;
        std::fs::rename(tmp, path).map_err(|e| e.to_string())
    }
}

/// Give the drag a readable preview while keeping its routing payload private.
fn drag_label(source: &gtk4::DragSource, label: &gtk4::Label) {
    let label = label.downgrade();
    source.connect_drag_begin(move |_, drag| {
        let Some(label) = label.upgrade() else { return };
        let preview = gtk4::Label::new(Some(&label.text()));
        preview.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        preview.set_max_width_chars(48);
        preview.set_margin_start(12);
        preview.set_margin_end(12);
        preview.set_margin_top(8);
        preview.set_margin_bottom(8);
        let frame = gtk4::Frame::new(None);
        frame.add_css_class("background");
        frame.add_css_class("osd");
        frame.set_child(Some(&preview));
        gtk4::DragIcon::for_drag(drag).set_child(Some(&frame));
    });
}

pub fn drag_source(widget: &impl IsA<gtk4::Widget>, key: &str, channel: u8, label: &gtk4::Label) {
    let source = gtk4::DragSource::new();
    source.set_actions(gdk::DragAction::COPY);
    let value = Camera {
        key: key.into(),
        channel,
    }
    .encode();
    source.connect_prepare(move |_, _, _| Some(gdk::ContentProvider::for_value(&value.to_value())));
    drag_label(&source, label);
    widget.add_controller(source);
}
type StreamStatus = Rc<dyn Fn(u64, &str, Option<Status>)>;
type StreamAlarms = Rc<dyn Fn(u64, &str, &[reoling::AlarmUpdate])>;

struct PendingStream {
    generation: u64,
    profile: reoling::StreamProfile,
    video: VideoView,
    link: Option<DeviceLink>,
    audio: Option<Arc<AudioOutput>>,
}
impl Drop for PendingStream {
    fn drop(&mut self) {
        self.video.reset();
        if let Some(audio) = self.audio.take() { audio.set_volume(0.0); audio.reset(); }
    }
}

type SettingsEvents = Rc<RefCell<Option<Box<dyn Fn(&str, DeviceEvent)>>>>;

struct Tile {
    settings_events: SettingsEvents,
    id: u64,
    on_status: StreamStatus,
    on_alarms: StreamAlarms,
    index: Cell<usize>,
    root: GtkBox,
    video: Rc<VideoView>,
    title: gtk4::Label,
    controls: GtkBox,
    quality: gtk4::ToggleButton,
    clear: gtk4::Button,
    profile: Cell<reoling::StreamProfile>,
    status: gtk4::Label,
    assigned: RefCell<Option<Camera>>,
    link: RefCell<Option<DeviceLink>>,
    generation: Cell<u64>,
    playing_generation: Cell<Option<u64>>,
    playing_profile: Cell<reoling::StreamProfile>,
    pending: RefCell<Option<PendingStream>>,
    attempted: Cell<bool>,
    failed: Cell<bool>,
    refused: Cell<bool>,
    trial: Cell<bool>,
    trial_gate: reoling::TrialGate,
    continuation: RefCell<Option<(bool, bridge::Carried)>>,
    stopped: Cell<bool>,
    selected: Cell<bool>,
    audio_volume: Cell<f64>,
    audio: RefCell<Option<Arc<AudioOutput>>>,
}
impl Tile {
    fn cancel_trial(&self) {
        if !self.trial.replace(false) { return; }
        self.trial_gate.cancel();
        if let Some(pending) = self.pending.borrow().as_ref() {
            if let Some(link) = &pending.link { link.cancel_trial(); }
        }
        self.continuation.borrow_mut().take();
        reoling::diag::masked(format_args!("TRIAL ended: cancelled"));
    }

    fn trial_available(&self) -> bool {
        self.selected.get() && self.refused.get() && !self.trial.get()
            && self.pending.borrow().as_ref().is_some_and(|p| p.link.is_some())
    }

    fn start_trial(&self) {
        if !self.trial_available() { return; }
        let Some(camera) = self.assigned.borrow().clone() else { return };
        self.trial.set(true);
        if let Some(pending) = self.pending.borrow().as_ref() {
            if let Some(link) = &pending.link {
                link.try_live(camera.channel, pending.profile, self.trial_gate.number());
            }
        }
        self.status.set_text("Trying other live view requests…");
    }

    fn set_audio_volume(&self, volume: f64) {
        let previous = self.audio_volume.replace(volume);
        if let Some(audio) = self.audio.borrow().as_ref() {
            audio.set_volume(volume);
            if volume == 0.0 && previous > 0.0 { audio.reset(); }
        }
    }
    fn stop_audio(&self) {
        if let Some(audio) = self.audio.borrow_mut().take() {
            audio.set_volume(0.0);
            audio.reset();
        }
    }
    fn set_profile(&self, profile: reoling::StreamProfile) {
        self.profile.set(profile);
        self.quality.set_active(profile == reoling::StreamProfile::Main);
        self.quality.set_label(if profile == reoling::StreamProfile::Main { "Main" } else { "Sub" });
    }
    fn hover(&self, hovered: bool) {
        self.controls.set_opacity(if hovered { 1.0 } else { 0.0 });
        self.controls.set_can_target(hovered);
        self.controls.set_sensitive(hovered);
    }
    fn update_quality(&self, device: &Device, channel: u8) {
        use reoling::StreamProfile::{Main, Sub};
        let streams = device.channels.iter().find(|c| c.channel_id == channel).map(|c| c.streams.as_slice());
        let supports = |profile| streams.is_none_or(|s| s.is_empty() || s.contains(&profile));
        if !supports(self.profile.get()) { self.profile.set(if supports(Sub) { Sub } else { Main }); }
        self.quality.set_active(self.profile.get() == Main);
        self.quality.set_label(if self.profile.get() == Main { "Main" } else { "Sub" });
        self.quality.set_sensitive(supports(Main) && supports(Sub));
    }

    fn report(&self, status: Option<Status>) {
        if let Some(camera) = self.assigned.borrow().as_ref() {
            (self.on_status)(self.id, &camera.key, status);
        }
    }
    fn stop(&self) {
        self.cancel_trial();
        self.failed.set(false);
        self.refused.set(false);
        self.stop_audio();
        self.report(None);
        self.generation.set(self.generation.get() + 1);
        self.playing_generation.set(None);
        self.pending.borrow_mut().take();
        self.attempted.set(false);
        self.link.borrow_mut().take();
        self.video.reset();
    }
    fn accepts(&self, generation: u64) -> bool {
        self.playing_generation.get() == Some(generation)
            || self.pending.borrow().as_ref().is_some_and(|p| p.generation == generation)
    }
    fn finish_switch(&self, generation: u64) -> bool {
        let ready = self.pending.borrow().as_ref()
            .is_some_and(|p| p.generation == generation && p.video.has_picture());
        if !ready { return false; }
        let mut pending = self.pending.borrow_mut().take().unwrap();
        self.video.take_picture_from(&pending.video);
        self.stop_audio();
        if let Some(audio) = pending.audio.take() {
            audio.set_volume(self.audio_volume.get());
            self.audio.replace(Some(audio));
        }
        self.link.replace(pending.link.take());
        self.playing_generation.set(Some(generation));
        self.playing_profile.set(pending.profile);
        self.failed.set(false);
        self.refused.set(false);
        self.trial.set(false);
        self.status.set_text("");
        self.report(Some(Status::Streaming));
        true
    }
    fn stream_failed(&self, generation: u64, reason: &str, status: Status) {
        if !self.accepts(generation) { return; }
        self.failed.set(true);
        self.cancel_trial();
        if self.pending.borrow().as_ref().is_some_and(|p| p.generation == generation) {
            self.pending.borrow_mut().take();
            if self.playing_generation.get().is_some() {
                self.set_profile(self.playing_profile.get());
                self.status.set_text(&format!("Quality change failed: {reason}"));
                self.report(Some(Status::Streaming));
                return;
            }
        } else if self.playing_generation.get() == Some(generation) {
            self.stop_audio();
            self.link.borrow_mut().take();
            self.playing_generation.set(None);
        } else {
            return;
        }
        self.status.set_text(reason);
        self.report(Some(status));
    }
    fn start(
        self: &Rc<Self>,
        device: Device,
        camera: Camera,
        password: Option<String>,
    ) {
        let continuation = self.continuation.borrow_mut().take();
        if continuation.is_none() { self.cancel_trial(); }
        self.failed.set(false);
        self.refused.set(false);
        self.stopped.set(false);
        self.update_quality(&device, camera.channel);
        self.pending.borrow_mut().take();
        self.attempted.set(true);
        // Switching back while an upgrade is loading needs no reconnect.
        if continuation.is_none() && self.link.borrow().is_some() && self.profile.get() == self.playing_profile.get() {
            self.status.set_text("");
            return;
        }
        self.generation.set(self.generation.get() + 1);
        let generation = self.generation.get();
        *self.pending.borrow_mut() = Some(PendingStream {
            generation, profile: self.profile.get(), video: VideoView::new(), link: None,
            audio: Some(Arc::new(AudioOutput::new(0.0))),
        });
        if self.link.borrow().is_none() {
            self.status.set_text("Connecting…");
            self.report(Some(Status::Connecting));
        } else {
            self.status.set_text("");
        }
        // Playing reports an encoded frame queued to GStreamer. Wait for a
        // drawable picture before retiring the stream still on screen.
        let weak = Rc::downgrade(self);
        let mut ready_since = None;
        glib::timeout_add_local(std::time::Duration::from_millis(20), move || {
            let Some(tile) = weak.upgrade() else { return glib::ControlFlow::Break };
            if !tile.pending.borrow().as_ref().is_some_and(|p| p.generation == generation) {
                return glib::ControlFlow::Break;
            }
            if tile.finish_switch(generation) { return glib::ControlFlow::Break; }
            let problem = tile.pending.borrow().as_ref().and_then(|p| p.video.problem());
            if let Some(reason) = problem {
                tile.stream_failed(generation, &reason, Status::Failed(reason.clone()));
                return glib::ControlFlow::Break;
            }
            if tile.failed.get() || tile.trial.get() {
                ready_since = None;
                return glib::ControlFlow::Continue;
            }
            if ready_since.get_or_insert_with(std::time::Instant::now).elapsed() >= std::time::Duration::from_secs(20) {
                let reason = "Stream did not produce video; Retry streams";
                tile.stream_failed(generation, reason, Status::Failed(reason.into()));
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let password = match password {
                Some(p) => Some(p),
                None => secrets::lookup(device.key.clone()).await,
            };
            let Some(tile) = weak.upgrade().filter(|t| t.accepts(generation)) else { return };
            let Some(password) = password else {
                tile.stream_failed(generation, "Use the device menu to log in, then Retry streams",
                    Status::LoginNeeded("No saved password".into()));
                return;
            };
            let (tx, mut rx) = tokio::sync::mpsc::channel::<bridge::SinkRequest>(1);
            let (replay_tx, _replay_rx) = tokio::sync::mpsc::channel(1);
            let network = reoling::transport::lan_search::current_network();
            let saved = device.saved_address_for(network);
            let legacy = continuation.as_ref().is_some_and(|(legacy, _)| *legacy);
            let carried = continuation.map(|(_, carried)| carried).unwrap_or_default();
            let link = bridge::spawn_device(
                device.target.clone(), device.username.clone(), password.clone(), saved, device.lan_rejected, false, tx, replay_tx,
                tile.pending.borrow().as_ref().unwrap().audio.as_ref().unwrap().clone(),
                tile.index.get() as u32 + 1, legacy, tile.trial_gate.clone(), carried,
            );
            let events = link.events.clone();
            tile.pending.borrow_mut().as_mut().unwrap().link = Some(link);
            let weak_sink = weak.clone();
            glib::spawn_future_local(async move {
                while let Some((codec, reply)) = rx.recv().await {
                    let Some(t) = weak_sink.upgrade().filter(|t| t.accepts(generation)) else { break };
                    let sink = if t.playing_generation.get() == Some(generation) {
                        t.video.ensure_sink_for(codec)
                    } else {
                        t.pending.borrow().as_ref().unwrap().video.ensure_sink_for(codec)
                    };
                    let _ = reply.send(sink);
                }
            });
            drop(tile);
            while let Ok(event) = events.recv().await {
                let Some(t) = weak.upgrade().filter(|t| t.accepts(generation)) else { return };
                let playing = t.playing_generation.get() == Some(generation);
                match event {
                    DeviceEvent::Alarms(alarms) => (t.on_alarms)(t.id, &camera.key, &alarms),
                    DeviceEvent::Channels(channels) => {
                        let offline: Vec<_> = channels.iter().filter(|c| !c.online).map(|c| reoling::AlarmUpdate {
                            channel_id: c.channel_id, states: [Some(false); 5],
                        }).collect();
                        (t.on_alarms)(t.id, &camera.key, &offline);
                    }
                    DeviceEvent::Connected(_) => {
                        if t.link.borrow().is_none() { t.report(Some(Status::Connected)); }
                        if let Some(pending) = t.pending.borrow().as_ref().filter(|p| p.generation == generation) {
                            if let Some(link) = &pending.link {
                                if legacy && t.trial.get() {
                                    link.try_live_after_cipher(camera.channel, pending.profile, t.trial_gate.number());
                                } else { link.play(camera.channel, pending.profile); }
                            }
                        }
                    }
                    DeviceEvent::Playing if playing => {
                        t.status.set_text("");
                        t.report(Some(Status::Streaming));
                    }
                    DeviceEvent::LoginRejected => {
                        t.stream_failed(generation, "Login rejected; update login in sidebar",
                            Status::LoginNeeded("Login rejected".into()));
                        return;
                    }
                    DeviceEvent::PlayFailed { reason, refused, .. } if !playing => {
                        t.trial.set(false);
                        t.failed.set(true);
                        t.refused.set(refused);
                        t.status.set_text(&reason);
                        // Keep the authenticated pending connection for the diagnostic trial.
                        // A failed upgrade leaves the old picture and audio playing.
                        t.report(Some(if t.playing_generation.get().is_some() { Status::Streaming } else { Status::Failed(reason) }));
                    }
                    DeviceEvent::TrialAccepted { stream, .. } => {
                        t.trial.set(false);
                        t.failed.set(false);
                        t.refused.set(false);
                        if let Some(pending) = t.pending.borrow_mut().as_mut() { pending.profile = stream; }
                        t.set_profile(stream);
                    }
                    DeviceEvent::TrialReconnect { legacy, message, carried } => {
                        let resume = legacy && t.trial.get() && t.selected.get();
                        t.trial.set(resume);
                        if !resume {
                            t.stream_failed(generation, message.unwrap_or(bridge::NO_FORM_ACCEPTED),
                                Status::Failed(message.unwrap_or(bridge::NO_FORM_ACCEPTED).into()));
                            return;
                        }
                        *t.continuation.borrow_mut() = Some((true, carried));
                        t.start(device.clone(), camera.clone(), Some(password.clone()));
                        return;
                    }
                    DeviceEvent::Lost(reason) | DeviceEvent::PlayFailed { reason, .. } => {
                        t.stream_failed(generation, &reason, Status::Failed(reason.clone()));
                        return;
                    }
                    event @ (DeviceEvent::Encoding { .. }
                        | DeviceEvent::ChannelEncodeProfiles { .. }
                        | DeviceEvent::ChannelVersion { .. }
                        | DeviceEvent::Settings { .. }
                        | DeviceEvent::SettingsDeferred(_)
                        | DeviceEvent::SettingsWritten { .. }
                        | DeviceEvent::ControlReply { msg_id: 57, .. }
                        | DeviceEvent::ControlFailed(_)) if playing && t.selected.get() => {
                        if let Some(handler) = t.settings_events.borrow().as_ref() {
                            handler(&camera.key, event);
                        }
                    }
                    _ => {}
                }
            }
            if let Some(t) = weak.upgrade() {
                t.stream_failed(generation, "Connection ended; Retry streams", Status::Failed("Connection ended".into()));
            }
        });
    }
}
impl Drop for Tile {
    fn drop(&mut self) {
        self.stop();
    }
}

type Catalog = Box<dyn Fn() -> (Vec<Device>, std::collections::HashMap<String, String>)>;
pub struct MultiView {
    settings_events: SettingsEvents,
    on_status: StreamStatus,
    on_alarms: StreamAlarms,
    pub root: GtkBox,
    pub layout_controls: GtkBox,
    changed: Rc<RefCell<Option<Box<dyn Fn()>>>>,
    stretch: Cell<bool>,
    grid: gtk4::Grid,
    config: RefCell<Config>,
    tiles: RefCell<Vec<Rc<Tile>>>,
    pub active: Cell<bool>,
    volume: Cell<f64>,
    pending_fill: Cell<bool>,
    catalog: Catalog,
    preset: gtk4::DropDown,
    name: gtk4::Entry,
    notice: gtk4::Label,
}
impl MultiView {
    pub fn new(catalog: Catalog, on_status: StreamStatus, on_alarms: StreamAlarms) -> Rc<Self> {
        let config = Config::load();
        let changed: Rc<RefCell<Option<Box<dyn Fn()>>>> = Rc::new(RefCell::new(None));
        let changes = changed.clone();
        let on_status: StreamStatus = Rc::new(move |id, key, status| {
            on_status(id, key, status);
            let changes = changes.clone();
            glib::idle_add_local_once(move || { if let Some(f) = changes.borrow().as_ref() { f(); } });
        });
        let root = GtkBox::new(Orientation::Vertical, 6);
        let controls = gtk4::FlowBox::new();
        controls.add_css_class("multi-view-controls");
        controls.set_selection_mode(gtk4::SelectionMode::None);
        controls.set_homogeneous(false);
        controls.set_min_children_per_line(1);
        controls.set_max_children_per_line(8);
        controls.set_column_spacing(6);
        controls.set_row_spacing(6);
        controls.set_halign(gtk4::Align::End);
        controls.set_valign(gtk4::Align::End);
        let layouts = GtkBox::new(Orientation::Horizontal, 0);
        layouts.add_css_class("linked");
        let buttons: Vec<_> = [4, 0, 3, 1, 2]
            .into_iter()
            .map(|i| (i, layout_button(i)))
            .collect();
        for (i, button) in &buttons {
            if *i != buttons[0].0 {
                button.set_group(Some(&buttons[0].1));
            }
            layouts.append(button);
        }
        buttons
            .iter()
            .find(|(i, _)| *i == config.selected)
            .unwrap()
            .1
            .set_active(true);
        let configure = gtk4::Button::with_label("Configure Layout");
        let retry = gtk4::Button::with_label("Retry streams");
        configure.set_tooltip_text(Some("Fill a new layout, then drag cameras onto tiles to rearrange them. × clears a tile."));
        let preset = gtk4::DropDown::from_strings(&["No saved presets"]);
        let load = gtk4::Button::with_label("Load preset");
        let name = gtk4::Entry::new();
        name.set_placeholder_text(Some("Preset name"));
        let save = gtk4::Button::with_label("Save preset");
        let delete = gtk4::Button::with_label("Delete preset");
        for child in [
            configure.clone().upcast(),
            retry.clone().upcast(),
            preset.clone().upcast::<gtk4::Widget>(),
            load.clone().upcast(),
            name.clone().upcast(),
            save.clone().upcast(),
            delete.clone().upcast(),
        ] {
            controls.insert(&child, -1);
        }
        let notice = gtk4::Label::new(None);
        notice.set_wrap(true);
        notice.set_visible(false);
        notice.connect_label_notify(|label| label.set_visible(!label.label().is_empty()));
        let grid = gtk4::Grid::new();
        let css = gtk4::CssProvider::new();
        css.load_from_data(
            ".multi-view-tile { background-color: mix(@theme_bg_color, white, 0.10); border: 2px solid transparent; border-radius: 0; }
             .multi-view-tile.active-tile { border-color: #3584e4; }
             .multi-view-controls > flowboxchild { padding: 0; }",
        );
        if let Some(display) = gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &css,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
        grid.set_column_homogeneous(true);
        grid.set_row_homogeneous(true);
        grid.set_column_spacing(4);
        grid.set_row_spacing(4);
        grid.set_vexpand(true);
        root.append(&grid);
        let layout_controls = GtkBox::new(Orientation::Horizontal, 6);
        layout_controls.append(&layouts);
        let menu = gtk4::MenuButton::new();
        menu.set_icon_name("open-menu-symbolic");
        menu.set_tooltip_text(Some("Layout configuration and presets"));
        let popup = gtk4::Popover::new();
        let content = GtkBox::new(Orientation::Vertical, 6);
        for edge in [&content] {
            edge.set_margin_top(8); edge.set_margin_bottom(8);
            edge.set_margin_start(8); edge.set_margin_end(8);
        }
        controls.set_max_children_per_line(2);
        content.append(&controls);
        content.append(&notice);
        popup.set_child(Some(&content));
        menu.set_popover(Some(&popup));
        layout_controls.append(&menu);
        let this = Rc::new(Self {
            settings_events: Rc::new(RefCell::new(None)),
            on_status,
            on_alarms,
            root,
            layout_controls,
            changed,
            stretch: Cell::new(false),
            grid,
            config: RefCell::new(config),
            tiles: RefCell::new(vec![]),
            active: Cell::new(false),
            volume: Cell::new(0.5),
            pending_fill: Cell::new(false),
            catalog,
            preset,
            name,
            notice,
        });
        for (index, button) in buttons {
            let w = Rc::downgrade(&this);
            button.connect_toggled(move |button| {
                if button.is_active() {
                    if let Some(m) = w.upgrade() {
                        let selected = m.selected_camera();
                        let mut c = m.config.borrow_mut();
                        c.selected = index;
                        if index == 4 {
                            if let Some(camera) = selected { c.slots[4][0] = Some(camera); c.configured[4] = true; }
                        }
                        m.pending_fill.set(index != 4 && !c.configured[index]);
                        drop(c);
                        m.save();
                        m.rebuild();
                    }
                }
            });
        }
        let w = Rc::downgrade(&this);
        configure.connect_clicked(move |_| { if let Some(m)=w.upgrade() { let i=m.config.borrow().selected; if !m.config.borrow().configured[i] { m.pending_fill.set(true); m.refresh(); } } });
        let w = Rc::downgrade(&this);
        retry.connect_clicked(move |_| {
            if let Some(m) = w.upgrade() {
                m.restart();
            }
        });
        let w = Rc::downgrade(&this);
        save.connect_clicked(move |_| {
            if let Some(m) = w.upgrade() {
                m.save_preset();
            }
        });
        let w = Rc::downgrade(&this);
        load.connect_clicked(move |_| {
            if let Some(m) = w.upgrade() {
                let p = m.selected_preset();
                if let Some(p) = p {
                    let mut c = m.config.borrow_mut();
                    c.slots[p.layout] = p.slots;
                    c.configured[p.layout] = true;
                    drop(c);
                    m.pending_fill.set(false);
                    m.save();
                    m.rebuild();
                }
            }
        });
        let w = Rc::downgrade(&this);
        delete.connect_clicked(move |_| {
            if let Some(m) = w.upgrade() {
                if let Some(p) = m.selected_preset() {
                    m.config
                        .borrow_mut()
                        .presets
                        .retain(|x| x.layout != p.layout || x.name != p.name);
                    m.save();
                    m.refresh_presets();
                }
            }
        });
        this.rebuild();
        this
    }
    pub fn connect_changed(&self, f: impl Fn() + 'static) {
        *self.changed.borrow_mut() = Some(Box::new(f));
    }
    fn changed(&self) {
        let changed = self.changed.clone();
        glib::idle_add_local_once(move || { if let Some(f) = changed.borrow().as_ref() { f(); } });
    }
    pub fn is_single(&self) -> bool { self.config.borrow().selected == 4 }
    fn selected_tile(&self) -> Option<Rc<Tile>> {
        self.tiles.borrow().iter().find(|tile| tile.selected.get()).cloned()
    }
    pub fn connect_settings_events(&self, handler: impl Fn(&str, DeviceEvent) + 'static) {
        *self.settings_events.borrow_mut() = Some(Box::new(handler));
    }

    /// Settings use the same authenticated connection as the selected live picture.
    pub fn settings_control(&self, channel: u8, send: impl FnOnce(&DeviceLink)) -> bool {
        let Some(tile) = self.selected_tile() else { return false };
        if !self.active.get() || tile.assigned.borrow().as_ref().is_none_or(|c| c.channel != channel) {
            return false;
        }
        let link = tile.link.borrow();
        let Some(link) = link.as_ref() else { return false };
        send(link);
        true
    }

    pub fn selected_camera(&self) -> Option<Camera> {
        self.selected_tile().and_then(|tile| tile.assigned.borrow().clone())
    }
    pub fn selected_video(&self) -> Option<Rc<VideoView>> {
        self.selected_tile().map(|tile| tile.video.clone())
    }
    pub fn selected_failed(&self) -> bool {
        self.selected_tile().is_some_and(|tile| tile.failed.get())
    }
    pub fn trial_available(&self, key: &str) -> bool {
        self.active.get() && self.selected_tile().is_some_and(|tile|
            tile.assigned.borrow().as_ref().is_some_and(|c| c.key == key) && tile.trial_available())
    }
    pub fn start_trial(&self, key: &str) {
        if self.trial_available(key) {
            if let Some(tile) = self.selected_tile() { tile.start_trial(); }
        }
    }
    pub fn cancel_trials(&self) {
        for tile in self.tiles.borrow().iter() { tile.cancel_trial(); }
    }
    pub fn selected_running(&self) -> bool {
        self.selected_tile().is_some_and(|tile| tile.playing_generation.get().is_some())
    }
    pub fn selected_stopped(&self) -> bool {
        self.selected_tile().is_some_and(|tile| tile.assigned.borrow().is_some() && tile.stopped.get())
    }
    pub fn selected_profile(&self) -> Option<reoling::StreamProfile> {
        self.selected_tile().map(|tile| tile.profile.get())
    }
    pub fn set_selected_profile(self: &Rc<Self>, profile: reoling::StreamProfile) {
        if let Some(tile) = self.selected_tile() {
            tile.set_profile(profile);
            tile.attempted.set(false);
            self.refresh();
            self.changed();
        }
    }
    pub fn restart_selected(self: &Rc<Self>) {
        if let Some(tile) = self.selected_tile() {
            tile.stop();
            tile.stopped.set(false);
            self.refresh();
            self.changed();
        }
    }

    pub fn toggle_selected(self: &Rc<Self>) {
        if let Some(tile) = self.selected_tile() {
            if tile.attempted.get() {
                tile.stop();
                tile.stopped.set(true);
                tile.status.set_text("Stopped");
            } else { tile.stopped.set(false); self.refresh(); }
            self.changed();
        }
    }
    pub fn assign_selected(self: &Rc<Self>, camera: Camera) {
        if let Some(tile) = self.selected_tile() {
            self.assign(tile.index.get(), Some(camera));
            self.changed();
        }
    }
    pub fn remember_single(&self, camera: Camera) {
        let mut c = self.config.borrow_mut();
        c.slots[4][0] = Some(camera.clone());
        c.configured[4] = true;
        let single = c.selected == 4;
        drop(c);
        if single {
            if let Some(tile) = self.selected_tile() { *tile.assigned.borrow_mut() = Some(camera); }
        }
        self.save();
    }
    pub fn set_stretch(&self, stretch: bool) {
        self.stretch.set(stretch);
        for tile in self.tiles.borrow().iter() { tile.video.widget().set_keep_aspect_ratio(!stretch); }
    }
    pub fn restart(self: &Rc<Self>) {
        self.stop_all();
        for tile in self.tiles.borrow().iter() { tile.stopped.set(false); }
        self.rebuild();
    }

    fn save(&self) {
        if let Err(e) = self.config.borrow().save() {
            self.notice.set_text(&format!("Could not save layout: {e}"));
        }
    }
    fn refresh_presets(&self) {
        let c = self.config.borrow();
        let names: Vec<&str> = c
            .presets
            .iter()
            .filter(|p| p.layout == c.selected)
            .map(|p| p.name.as_str())
            .collect();
        self.preset.set_model(Some(&gtk4::StringList::new(&names)));
        self.preset.set_selected(0);
    }
    fn selected_preset(&self) -> Option<Preset> {
        let c = self.config.borrow();
        c.presets
            .iter()
            .filter(|p| p.layout == c.selected)
            .nth(self.preset.selected() as usize)
            .cloned()
    }
    fn save_preset(&self) {
        let name = self.name.text().trim().to_string();
        if name.is_empty() {
            self.notice.set_text("Enter a name for the preset.");
            return;
        }
        let mut c = self.config.borrow_mut();
        let i = c.selected;
        let p = Preset {
            name: name.clone(),
            layout: i,
            slots: c.slots[i].clone(),
        };
        if let Some(old) = c
            .presets
            .iter_mut()
            .find(|p| p.layout == i && p.name == name)
        {
            *old = p;
        } else {
            c.presets.push(p);
        }
        drop(c);
        self.save();
        self.refresh_presets();
    }
    pub fn set_active(self: &Rc<Self>, active: bool) {
        if self.active.replace(active) == active {
            return;
        }
        if active {
            self.rebuild();
        } else {
            self.stop_all();
        }
    }
    pub fn stop_all(&self) {
        for tile in self.tiles.borrow().iter() {
            tile.stop();
        }
    }
    // Resolve a new layout before matching tiles, so its streams can be reused.
    fn fill_pending(&self, devices: &[Device]) -> bool {
        if !self.pending_fill.get() { return false; }
        if devices.is_empty() {
            self.notice
                .set_text("Waiting for devices and channel lists…");
            return false;
        }
        let mut cameras = vec![];
        for d in devices {
            if d.multi_channel && d.channels.is_empty() {
                continue;
            }
            if d.channels.is_empty() {
                cameras.push(Camera {
                    key: d.key.clone(),
                    channel: d.channel,
                });
            } else {
                cameras.extend(d.channels.iter().filter(|c| c.online).map(|c| Camera {
                    key: d.key.clone(),
                    channel: c.channel_id,
                }));
            }
        }
        if cameras.is_empty() {
            self.notice
                .set_text("No cameras available yet. Log in using the sidebar.");
            return false;
        }
        let mut c = self.config.borrow_mut();
        let i = c.selected;
        c.slots[i] = cameras
            .into_iter()
            .map(Some)
            .chain(std::iter::repeat(None))
            .take(cells(i).len())
            .collect();
        c.configured[i] = true;
        drop(c);
        self.pending_fill.set(false);
        self.save();
        true
    }
    pub fn refresh(self: &Rc<Self>) {
        if !self.active.get() { return; }
        let (devices, passwords) = (self.catalog)();
        if self.fill_pending(&devices) {
            self.rebuild();
            return;
        }
        for tile in self.tiles.borrow().iter() {
            let camera = tile.assigned.borrow().clone();
            let Some(camera) = camera else { continue };
            if !devices.iter().any(|d| d.key == camera.key) {
                if tile.attempted.get() {
                    tile.stop();
                }
                tile.status
                    .set_text("Device unavailable; replace or clear this tile");
                continue;
            }
            if tile.attempted.get() || tile.stopped.get() {
                continue;
            }
            if let Some(d) = devices.iter().find(|d| d.key == camera.key) {
                let label = d
                    .channels
                    .iter()
                    .find(|c| c.channel_id == camera.channel)
                    .map(|c| c.name.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("Channel {}", u16::from(camera.channel) + 1));
                tile.title.set_text(&format!("{} · {}", d.name, label));
                tile.start(
                    d.clone(),
                    camera,
                    passwords.get(&d.key).cloned(),
                );
            } else {
                tile.status
                    .set_text("Device unavailable; replace or clear this tile");
            }
        }
    }
    fn assign(self: &Rc<Self>, index: usize, camera: Option<Camera>) {
        let mut c = self.config.borrow_mut();
        let i = c.selected;
        c.slots[i][index] = camera.clone();
        c.configured[i] = true;
        drop(c);
        self.pending_fill.set(false);
        self.save();
        let tile = self.tiles.borrow()[index].clone();
        tile.stop();
        tile.stopped.set(false);
        *tile.assigned.borrow_mut() = camera;
        tile.set_profile(default_profile(i, index));
        tile.quality.set_sensitive(tile.assigned.borrow().is_some());
        tile.title.set_text(&format!("Tile {}", index + 1));
        tile.status.set_text(if tile.assigned.borrow().is_some() {
            "Waiting…"
        } else {
            "Drop camera here"
        });
        self.refresh();
    }
    fn select_tile(&self, index: usize) {
        let tiles = self.tiles.borrow();
        if index >= tiles.len() { return; }
        if tiles[index].selected.get() { return; }
        // Silence the old selection before enabling the new one.
        for tile in tiles.iter() {
            tile.set_audio_volume(0.0);
            tile.cancel_trial();
            tile.selected.set(false);
            tile.root.remove_css_class("active-tile");
        }
        let tile = &tiles[index];
        tile.selected.set(true);
        tile.root.add_css_class("active-tile");
        if self.active.get() { tile.set_audio_volume(self.volume.get()); }
        drop(tiles);
        self.changed();
    }
    pub fn set_volume(&self, volume: f64) {
        self.volume.set(volume);
        for tile in self.tiles.borrow().iter() {
            tile.set_audio_volume(if self.active.get() && tile.selected.get() { volume } else { 0.0 });
        }
    }

    fn swap_tiles(self: &Rc<Self>, a: usize, b: usize) {
        let mut config = self.config.borrow_mut();
        let layout = config.selected;
        if a == b || a >= config.slots[layout].len() || b >= config.slots[layout].len() { return; }
        config.slots[layout].swap(a, b);
        config.configured[layout] = true;
        drop(config);
        self.pending_fill.set(false);
        let mut tiles = self.tiles.borrow_mut();
        self.grid.remove(&tiles[a].root);
        self.grid.remove(&tiles[b].root);
        tiles.swap(a, b);
        let positions = cells(layout);
        for i in [a, b] {
            tiles[i].index.set(i);
            tiles[i].hover(false);
            let profile = default_profile(layout, i);
            if matches!(layout, 1 | 2) && tiles[i].assigned.borrow().is_some()
                && tiles[i].profile.get() != profile
            {
                tiles[i].set_profile(profile);
                // Warm the destination's quality while the current stream plays.
                if self.active.get() { tiles[i].attempted.set(false); }
            }
            if tiles[i].assigned.borrow().is_none() { tiles[i].title.set_text(&format!("Tile {}", i + 1)); }
            let (x, y, w, h) = positions[i];
            self.grid.attach(&tiles[i].root, x, y, w, h);
        }
        drop(tiles);
        self.save();
        self.refresh();
        self.changed();
    }

    fn drop_panned_tile(self: &Rc<Self>, source: &Tile, x: f64, y: f64) -> bool {
        if source.assigned.borrow().is_none() { return false; }
        let Some(point) = source.video.widget().compute_point(
            &self.grid, &gtk4::graphene::Point::new(x as f32, y as f32),
        ) else { return false };
        let target = self.tiles.borrow().iter().find(|tile| {
            tile.id != source.id && tile.root.is_mapped()
                && tile.root.compute_bounds(&self.grid).is_some_and(|bounds| bounds.contains_point(&point))
        }).map(|tile| tile.index.get());
        let Some(target) = target else { return false };
        self.swap_tiles(source.index.get(), target);
        true
    }

    fn drop_tile(self: &Rc<Self>, payload: &str, target: usize) -> bool {
        let Some(id) = payload.strip_prefix("reoling-tile:").and_then(|s| s.parse::<u64>().ok()) else { return false };
        let source = self.tiles.borrow().iter().position(|t| t.id == id);
        let Some(source) = source else { return false };
        self.swap_tiles(source, target);
        true
    }

    fn rebuild(self: &Rc<Self>) {
        if self.active.get() && self.pending_fill.get() {
            self.fill_pending(&(self.catalog)().0);
        }
        let selected_id = self.selected_tile().map(|tile| tile.id);
        let mut previous = std::mem::take(&mut *self.tiles.borrow_mut());
        for tile in &previous {
            tile.set_audio_volume(0.0);
            tile.cancel_trial();
            tile.selected.set(false);
            tile.root.remove_css_class("active-tile");
        }
        while let Some(child) = self.grid.first_child() {
            self.grid.remove(&child);
        }
        let c = self.config.borrow();
        let layout = c.selected;
        let slots = c.slots[layout].clone();
        drop(c);
        for (index, (x, y, w, h)) in cells(layout).into_iter().enumerate() {
            // Match by device and channel, not by slot. Consume each match once
            // because a camera may appear more than once in a saved layout.
            let matches = |tile: &Rc<Tile>| *tile.assigned.borrow() == slots[index];
            let selected = previous.iter().position(|tile| Some(tile.id) == selected_id && matches(tile));
            let old = if layout == 4 { selected } else { None }
                .or_else(|| previous.iter().position(matches));
            if let Some(old) = old {
                let tile = previous.remove(old);
                tile.index.set(index);
                tile.hover(false);
                if slots[index].is_none() { tile.title.set_text(&format!("Tile {}", index + 1)); }
                self.grid.attach(&tile.root, x, y, w, h);
                self.tiles.borrow_mut().push(tile);
                continue;
            }
            let root = GtkBox::new(Orientation::Vertical, 0);
            root.add_css_class("multi-view-tile");
            root.set_hexpand(true);
            root.set_vexpand(true);
            // Keep the camera name for the drag preview, without a visible header.
            let title = gtk4::Label::new(Some(&format!("Tile {}", index + 1)));
            let clear = gtk4::Button::with_label("×");
            clear.set_tooltip_text(Some("Clear tile"));
            let controls = GtkBox::new(Orientation::Horizontal, 2);
            let quality = gtk4::ToggleButton::with_label("Sub");
            quality.set_tooltip_text(Some("Switch between Main and Sub stream"));
            quality.set_sensitive(slots[index].is_some());
            controls.append(&quality);
            controls.append(&clear);
            controls.add_css_class("osd");
            controls.set_halign(gtk4::Align::End);
            controls.set_valign(gtk4::Align::Start);
            controls.set_margin_top(6);
            controls.set_margin_end(6);
            let video = Rc::new(VideoView::new());
            video.widget().set_keep_aspect_ratio(!self.stretch.get());
            video.widget().set_hexpand(true);
            video.widget().set_vexpand(true);
            let overlay = gtk4::Overlay::new();
            overlay.set_hexpand(true);
            overlay.set_vexpand(true);
            overlay.set_child(Some(video.widget()));
            overlay.add_overlay(&controls);
            let status = gtk4::Label::new(Some(if slots[index].is_some() {
                "Waiting…"
            } else {
                "Drop camera here"
            }));
            status.set_wrap(true);
            status.set_max_width_chars(24);
            status.set_can_target(false);
            status.set_halign(gtk4::Align::Center);
            status.set_valign(gtk4::Align::Center);
            overlay.add_overlay(&status);
            root.append(&overlay);
            let tile = Rc::new(Tile {
                settings_events: self.settings_events.clone(),
                id: rand::random(),
                on_status: Rc::clone(&self.on_status),
                on_alarms: Rc::clone(&self.on_alarms),
                index: Cell::new(index),
                root,
                video,
                title,
                controls,
                quality,
                clear: clear.clone(),
                profile: Cell::new(default_profile(layout, index)),
                status,
                assigned: RefCell::new(slots[index].clone()),
                link: RefCell::new(None),
                generation: Cell::new(0),
                playing_generation: Cell::new(None),
                playing_profile: Cell::new(default_profile(layout, index)),
                pending: RefCell::new(None),
                attempted: Cell::new(false),
                failed: Cell::new(false),
                refused: Cell::new(false),
                trial: Cell::new(false),
                trial_gate: reoling::TrialGate::default(),
                continuation: RefCell::new(None),
                stopped: Cell::new(false),
                selected: Cell::new(false),
                audio_volume: Cell::new(0.0),
                audio: RefCell::new(None),
            });
            let weak_tile = Rc::downgrade(&tile);
            tile.video.connect_problem(move |text| {
                if let Some(tile) = weak_tile.upgrade() { tile.status.set_text(text); }
            });
            tile.set_profile(default_profile(layout, index));
            tile.hover(false);
            let motion = gtk4::EventControllerMotion::new();
            let weak_tile = Rc::downgrade(&tile);
            motion.connect_enter(move |_, _, _| { if let Some(t) = weak_tile.upgrade() { t.hover(true); } });
            let weak_tile = Rc::downgrade(&tile);
            motion.connect_leave(move |_| { if let Some(t) = weak_tile.upgrade() { t.hover(false); } });
            tile.root.add_controller(motion);
            let weak = Rc::downgrade(self);
            let weak_tile = Rc::downgrade(&tile);
            tile.quality.connect_clicked(move |button| {
                if let (Some(m), Some(t)) = (weak.upgrade(), weak_tile.upgrade()) {
                    if t.assigned.borrow().is_none() { return; }
                    t.profile.set(if button.is_active() { reoling::StreamProfile::Main } else { reoling::StreamProfile::Sub });
                    button.set_label(if button.is_active() { "Main" } else { "Sub" });
                    t.attempted.set(false);
                    m.refresh();
                }
            });
            let weak = Rc::downgrade(self);
            let weak_tile = Rc::downgrade(&tile);
            tile.clear.connect_clicked(move |_| {
                if let (Some(m), Some(tile)) = (weak.upgrade(), weak_tile.upgrade()) {
                    m.assign(tile.index.get(), None);
                }
            });
            let target = tile.video.widget();
            let click = gtk4::GestureClick::new();
            click.set_button(1);
            let weak = Rc::downgrade(self);
            let weak_tile = Rc::downgrade(&tile);
            // A pan claims the sequence, cancelling this click. The
            // controls have their own handlers and do not select a tile.
            click.connect_released(move |_, presses, _, _| {
                if presses == 1 {
                    if let (Some(m), Some(tile)) = (weak.upgrade(), weak_tile.upgrade()) {
                        m.select_tile(tile.index.get());
                    }
                }
            });
            target.add_controller(click);
            let weak = Rc::downgrade(self);
            let weak_tile = Rc::downgrade(&tile);
            target.connect_pan_drop(move |x, y| {
                match (weak.upgrade(), weak_tile.upgrade()) {
                    (Some(view), Some(tile)) => view.drop_panned_tile(&tile, x, y),
                    _ => false,
                }
            });
            let source = gtk4::DragSource::new();
            source.set_actions(gdk::DragAction::MOVE);
            let weak_tile = Rc::downgrade(&tile);
            source.connect_prepare(move |_, _, _| {
                let tile = weak_tile.upgrade()?;
                // Zoomed drags stay with the pan gesture until release. Starting
                // native DnD here would cancel that gesture before the target is known.
                if tile.video.widget().is_panning() { return None; }
                tile.assigned.borrow().as_ref()?;
                Some(gdk::ContentProvider::for_value(&format!("reoling-tile:{}", tile.id).to_value()))
            });
            drag_label(&source, &tile.title);
            target.add_controller(source);
            let drop = gtk4::DropTarget::new(String::static_type(), gdk::DragAction::COPY | gdk::DragAction::MOVE);
            let weak = Rc::downgrade(self);
            let weak_tile = Rc::downgrade(&tile);
            drop.connect_drop(move |_, v, _, _| {
                let Some(m) = weak.upgrade() else {
                    return false;
                };
                let Some(tile) = weak_tile.upgrade() else { return false; };
                let Ok(payload) = v.get::<String>() else { return false; };
                if payload.starts_with("reoling-tile:") { return m.drop_tile(&payload, tile.index.get()); }
                let Some(camera) = Camera::decode(&payload) else {
                    return false;
                };
                let (devices, _) = (m.catalog)();
                if !devices.iter().any(|d| {
                    d.key == camera.key
                        && (d.channels.iter().any(|c| c.channel_id == camera.channel)
                            || (d.channels.is_empty() && d.channel == camera.channel))
                }) {
                    return false;
                }
                let Some(tile) = weak_tile.upgrade() else {
                    return false;
                };
                m.assign(tile.index.get(), Some(camera));
                true
            });
            tile.root.add_controller(drop);
            self.grid.attach(&tile.root, x, y, w, h);
            self.tiles.borrow_mut().push(tile);
        }
        // Stop removed cameras even if a callback still holds a tile reference.
        for tile in previous { tile.stop(); }
        self.select_tile(0);
        self.refresh_presets();
        self.refresh();
        self.changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a GTK display and temporary XDG_CONFIG_HOME"]
    fn selected_tile_trials_cancel_on_selection_and_stop() {
        gtk4::init().unwrap();
        let view = MultiView::new(Box::new(|| (vec![], Default::default())),
            Rc::new(|_, _, _| {}), Rc::new(|_, _, _| {}));
        view.config.borrow_mut().selected = 0;
        view.rebuild();
        view.active.set(true);
        let tile = view.tiles.borrow()[0].clone();
        *tile.assigned.borrow_mut() = Some(Camera { key: "abc".into(), channel: 3 });
        let (link, mut commands) = bridge::tests::listened();
        *tile.pending.borrow_mut() = Some(PendingStream { generation: 1,
            profile: reoling::StreamProfile::Sub, video: VideoView::new(), link: Some(link), audio: None });
        tile.failed.set(true);
        tile.refused.set(true);
        assert!(view.selected_failed());
        assert!(view.trial_available("abc"));
        assert!(!view.trial_available("another"));
        view.start_trial("abc");
        assert_eq!(commands.said(), ["TryLive 3 Sub 0"]);
        assert!(!view.trial_available("abc"), "one trial at a time");
        view.select_tile(1);
        assert_eq!(commands.said(), ["CancelTrial"]);
        assert!(tile.trial_gate.cancelled(0));
        view.select_tile(0);
        view.start_trial("abc");
        assert_eq!(commands.said(), ["TryLive 3 Sub 1"]);
        tile.stop();
        assert_eq!(commands.said(), ["CancelTrial", "Shutdown"]);
        assert!(!view.trial_available("abc"));
        assert!(!view.selected_failed());
    }

    #[test]
    #[ignore = "requires GTK, GStreamer and temporary XDG_CONFIG_HOME"]
    fn layout_changes_preserve_streams_and_only_stop_removed_cameras() {
        let config_dir = std::env::var_os("XDG_CONFIG_HOME").unwrap();
        assert!(std::path::Path::new(&config_dir).starts_with(std::env::temp_dir()));
        gtk4::init().unwrap();
        gstreamer::init().unwrap();
        let mut device = Device::new(bridge::ConnectTarget::Uid("test-only".into()));
        device.key = "abcdef".into();
        device.channel = 7;
        let view = MultiView::new(Box::new(move || (vec![device.clone()], Default::default())),
             Rc::new(|_, _, _| {}), Rc::new(|_, _, _| {}));
        let choose = |layout| {
            let mut child = view.layout_controls.first_child().unwrap().first_child();
            while let Some(widget) = child {
                child = widget.next_sibling();
                if widget.widget_name() == format!("layout-{layout}") {
                    widget.downcast::<gtk4::ToggleButton>().unwrap().emit_clicked();
                    return;
                }
            }
            panic!("missing layout button");
        };
        let camera = |channel| Some(Camera { key: "abcdef".into(), channel });
        {
            let mut config = view.config.borrow_mut();
            config.slots[3] = (0..9).map(camera).collect();
            config.configured[3] = true;
        }
        choose(3);
        let original = view.tiles.borrow().clone();
        for (index, tile) in original.iter().enumerate() {
            tile.attempted.set(true);
            tile.generation.set(10 + index as u64);
            tile.playing_generation.set(Some(tile.generation.get()));
            tile.link.replace(Some(DeviceLink::disconnected_for_test()));
        }
        view.active.set(true);
        // A live tile can be connected without a sidebar/control connection.
        let selected = view.selected_camera().unwrap();
        let sent = Cell::new(false);
        assert!(view.settings_control(selected.channel, |_| sent.set(true)));
        assert!(sent.get());
        assert!(!view.settings_control(255, |_| panic!("wrong channel")));
        view.active.set(false);
        assert!(!view.settings_control(selected.channel, |_| panic!("inactive layout")));
        view.active.set(true);
        view.set_volume(0.65);
        let kept = original[7].clone();
        let audio = Arc::new(AudioOutput::new(0.0));
        kept.audio.replace(Some(audio.clone()));
        kept.video.ensure_sink_for(reoling::VideoType::H264).unwrap();
        let picture = kept.video.widget().paintable();
        kept.pending.replace(Some(PendingStream {
            generation: 99, profile: reoling::StreamProfile::Main, video: VideoView::new(),
            link: Some(DeviceLink::disconnected_for_test()), audio: None,
        }));
        {
            let mut config = view.config.borrow_mut();
            config.slots[0] = vec![camera(7), camera(2), camera(7), None];
            config.configured[0] = true;
        }
        choose(0);
        assert!(Rc::ptr_eq(&kept, &view.tiles.borrow()[0]));
        assert!(Rc::ptr_eq(&original[2], &view.tiles.borrow()[1]));
        assert!(!Rc::ptr_eq(&kept, &view.tiles.borrow()[2]), "duplicate slots own distinct streams");
        assert_eq!(kept.generation.get(), 17);
        assert_eq!(kept.playing_generation.get(), Some(17));
        assert!(kept.link.borrow().is_some());
        assert_eq!(kept.pending.borrow().as_ref().unwrap().generation, 99);
        assert_eq!(kept.video.widget().paintable(), picture);
        assert_eq!(audio.volume(), 0.65);
        assert!(original[0].link.borrow().is_none());
        assert!(original[0].playing_generation.get().is_none());
        // Keep the selected instance even when another tile shows that camera.
        view.swap_tiles(0, 2);
        assert!(Rc::ptr_eq(&kept, &view.tiles.borrow()[2]));
        // A selected camera moves to 1×1 without resetting its Sub stream,
        // its pending quality change, or its decoder.
        choose(4);
        assert_eq!(view.tiles.borrow().len(), 1);
        assert!(Rc::ptr_eq(&kept, &view.tiles.borrow()[0]));
        assert_eq!(kept.profile.get(), reoling::StreamProfile::Sub);
        assert_eq!(kept.playing_generation.get(), Some(17));
        assert_eq!(kept.video.widget().paintable(), picture);
        assert_eq!(audio.volume(), 0.65);
        // Growing a previously unused layout must fill it before matching.
        choose(1);
        assert!(Rc::ptr_eq(&kept, &view.tiles.borrow()[0]));
        assert_eq!(kept.playing_generation.get(), Some(17));
        assert_eq!(kept.index.get(), 0);
        view.restart();
        assert!(kept.playing_generation.get().is_none(), "Retry explicitly retires existing streams");
        assert!(kept.pending.borrow().as_ref().is_none_or(|pending| pending.generation != 99));
        view.stop_all();
    }
    #[test]
    #[ignore = "requires display, ffmpeg, gtk4paintablesink and temporary XDG_CONFIG_HOME"]
    fn quality_handoff_keeps_live_video_until_replacement_is_drawable() {
        let config_dir = std::env::var_os("XDG_CONFIG_HOME").unwrap();
        assert!(std::path::Path::new(&config_dir).starts_with(std::env::temp_dir()));
        gtk4::init().unwrap();
        gstreamer::init().unwrap();
        let view = MultiView::new(Box::new(|| (vec![], Default::default())),
            Rc::new(|_, _, _| {}), Rc::new(|_, _, _| {}));
        let tile = view.tiles.borrow()[0].clone();
        let frame = |size: &str| {
            let output = std::process::Command::new("ffmpeg").args([
                "-v", "error", "-f", "lavfi", "-i", &format!("testsrc2=size={size}:rate=25"),
                "-frames:v", "1", "-c:v", "libx264", "-preset", "ultrafast", "-tune", "zerolatency",
                "-f", "h264", "pipe:1",
            ]).output().unwrap();
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            reoling::VideoFrame { video_type: reoling::VideoType::H264, is_keyframe: true,
                microseconds: 0, data: output.stdout }
        };
        let pump = |until: &dyn Fn() -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !until() {
                assert!(std::time::Instant::now() < deadline, "video did not become drawable");
                while glib::MainContext::default().pending() { glib::MainContext::default().iteration(false); }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        let feed = |sink: &super::super::video_view::VideoSink, mut frame: reoling::VideoFrame| {
            for i in 0..100 { frame.microseconds = i * 40_000; sink.push_frame(&frame); }
        };
        let sub = tile.video.ensure_sink_for(reoling::VideoType::H264).unwrap();
        feed(&sub, frame("160x90"));
        pump(&|| tile.video.has_picture());
        tile.playing_generation.set(Some(1));
        tile.playing_profile.set(reoling::StreamProfile::Sub);
        tile.set_audio_volume(0.65);
        let old_audio = Arc::new(AudioOutput::new(0.65));
        tile.audio.replace(Some(old_audio.clone()));
        let old_picture = tile.video.widget().paintable().unwrap();
        let updates = Rc::new(Cell::new(0));
        let updated = updates.clone();
        old_picture.connect_invalidate_contents(move |_| updated.set(updated.get() + 1));
        let stage = |generation| {
            tile.set_profile(reoling::StreamProfile::Main);
            *tile.pending.borrow_mut() = Some(PendingStream { generation,
                profile: reoling::StreamProfile::Main, video: VideoView::new(), link: None,
                audio: Some(Arc::new(AudioOutput::new(0.0))) });
        };
        stage(2);
        assert_eq!(tile.pending.borrow().as_ref().unwrap().audio.as_ref().unwrap().volume(), 0.0);
        assert!(!tile.finish_switch(2));
        pump(&|| updates.get() > 2);
        assert_eq!(tile.video.widget().paintable().unwrap(), old_picture);
        tile.stream_failed(2, "test failure", Status::Failed("test failure".into()));
        assert_eq!(tile.profile.get(), reoling::StreamProfile::Sub);
        assert_eq!(tile.video.widget().paintable().unwrap(), old_picture);
        assert!(tile.accepts(1));
        assert!(!tile.accepts(2));
        assert_eq!(old_audio.volume(), 0.65);
        stage(3);
        let main = tile.pending.borrow().as_ref().unwrap().video.ensure_sink_for(reoling::VideoType::H264).unwrap();
        // A pipeline alone, even after receiving encoded data, is not ready.
        assert!(!tile.finish_switch(3));
        feed(&main, frame("320x180"));
        assert_eq!(tile.video.widget().paintable().unwrap(), old_picture);
        pump(&|| tile.finish_switch(3));
        assert_eq!(tile.video.widget().paintable().unwrap().intrinsic_width(), 320);
        assert_eq!(tile.playing_profile.get(), reoling::StreamProfile::Main);
        assert!(!tile.accepts(1));
        assert!(tile.accepts(3));
        assert_eq!(old_audio.volume(), 0.0);
        let new_audio = tile.audio.borrow().as_ref().unwrap().clone();
        assert_eq!(new_audio.volume(), 0.65);
        // Late events from the retired stream cannot clear the new one.
        tile.stream_failed(1, "late failure", Status::Failed("late failure".into()));
        assert_eq!(tile.playing_generation.get(), Some(3));
        stage(4);
        tile.stop();
        assert!(!tile.finish_switch(4));
        assert!(!tile.accepts(3));
        assert!(!tile.accepts(4));
        assert_eq!(new_audio.volume(), 0.0);
        assert!(tile.video.widget().paintable().is_none());
        // Allow asynchronous pipeline teardown to finish on the GTK loop.
        let end = std::time::Instant::now() + std::time::Duration::from_millis(200);
        while std::time::Instant::now() < end {
            while glib::MainContext::default().pending() { glib::MainContext::default().iteration(false); }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    #[test]
    #[ignore = "requires a display and a temporary XDG_CONFIG_HOME"]
    fn layout_controls_save_restore_and_clear_only_one_tile() {
        let config_dir = std::env::var_os("XDG_CONFIG_HOME").expect("temporary XDG_CONFIG_HOME");
        assert!(std::path::Path::new(&config_dir).starts_with(std::env::temp_dir()));
        gtk4::init().unwrap();
        let reports = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&reports);
        let view = MultiView::new(
            Box::new(|| (vec![], Default::default())),

            Rc::new(move |id, key, status| {
                received.borrow_mut().push((id, key.to_string(), status))
            }),
            Rc::new(|_, _, _| {}),
        );
        let group = view.layout_controls.first_child().unwrap();
        let menu = view.layout_controls.last_child().unwrap().downcast::<gtk4::MenuButton>().unwrap();
        let popup = menu.popover().unwrap();
        let controls = popup.child().unwrap().first_child().unwrap().downcast::<gtk4::FlowBox>().unwrap();
        assert_eq!(view.root.first_child().unwrap(), view.grid.clone().upcast::<gtk4::Widget>());
        assert!(!popup.is_visible(), "layout configuration starts collapsed");
        assert!(view.is_single());
        assert_eq!(view.tiles.borrow().len(), 1);
        let mut buttons = Vec::new();
        let mut child = group.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            buttons.push(widget.downcast::<gtk4::ToggleButton>().unwrap());
        }
        assert_eq!(buttons.len(), NAMES.len());
        assert!(buttons[0].is_active());
        let select = |layout: usize| {
            let button = buttons
                .iter()
                .find(|b| b.widget_name() == format!("layout-{layout}"))
                .unwrap();
            button.emit_clicked();
            assert!(button.is_active());
            assert_eq!(buttons.iter().filter(|b| b.is_active()).count(), 1);
            assert_eq!(view.config.borrow().selected, layout);
            assert_eq!(Config::load().selected, layout);
        };
        select(2);
        select(2); // Clicking the selected layout keeps it selected.
        assert_eq!(view.tiles.borrow().len(), 8);
        let camera = Camera {
            key: "abcdef".into(),
            channel: 7,
        };
        view.assign(0, Some(camera.clone()));
        view.assign(1, Some(camera.clone()));
        let first_id = view.tiles.borrow()[0].id;
        view.tiles.borrow()[0].report(Some(Status::Streaming));
        assert_eq!(
            reports.borrow().last().unwrap(),
            &(first_id, camera.key.clone(), Some(Status::Streaming))
        );
        let unchanged = view.tiles.borrow()[1].clone();
        view.name.set_text("Garden");
        view.save_preset();
        let clear = view.tiles.borrow()[0].clear.clone();
        clear.emit_clicked();
        assert_eq!(
            reports.borrow().last().unwrap(),
            &(first_id, camera.key.clone(), None),
            "clearing a tile removes its sidebar status"
        );
        assert!(view.config.borrow().slots[2][0].is_none());
        assert!(Rc::ptr_eq(&unchanged, &view.tiles.borrow()[1]));
        assert_eq!(
            view.selected_preset().unwrap().slots[0],
            Some(camera.clone())
        );
        let load = controls.child_at_index(3).unwrap().child().unwrap()
            .downcast::<gtk4::Button>().unwrap();
        load.emit_clicked();
        assert_eq!(view.config.borrow().slots[2][0], Some(camera));
        let restored = Config::load();
        assert_eq!(restored.selected, 2);
        assert_eq!(restored.slots, view.config.borrow().slots);
        for layout in 0..4 {
            select(layout);
            let first_camera = Camera { key: "abcdef".into(), channel: 1 };
            let other_camera = Camera { key: "abcdef".into(), channel: 2 };
            view.assign(0, Some(first_camera));
            view.assign(3, Some(other_camera));
            let first = view.tiles.borrow()[0].clone();
            let other = view.tiles.borrow()[3].clone();
            assert!(first.selected.get(), "new layouts select the top-left tile");
            assert!(first.root.has_css_class("active-tile"));
            assert!(!other.selected.get());
            let first_audio = Arc::new(AudioOutput::new(0.0));
            let other_audio = Arc::new(AudioOutput::new(0.0));
            first.audio.replace(Some(first_audio.clone()));
            other.audio.replace(Some(other_audio.clone()));
            view.active.set(true);
            view.set_volume(0.65);
            assert_eq!(first_audio.volume(), 0.65);
            assert_eq!(other_audio.volume(), 0.0);
            let slots = view.config.borrow().slots[layout].clone();
            let profiles = (first.profile.get(), other.profile.get());
            let generations = (first.generation.get(), other.generation.get());
            let controllers = other.video.widget().observe_controllers();
            let click = (0..controllers.n_items())
                .filter_map(|i| controllers.item(i))
                .find_map(|c| c.downcast::<gtk4::GestureClick>().ok()).unwrap();
            click.emit_by_name::<()>("released", &[&1i32, &0.0f64, &0.0f64]);
            assert!(Rc::ptr_eq(&first, &view.tiles.borrow()[0]));
            assert!(Rc::ptr_eq(&other, &view.tiles.borrow()[3]));
            assert_eq!(view.config.borrow().slots[layout], slots, "clicks do not swap cameras");
            assert_eq!((first.profile.get(), other.profile.get()), profiles);
            assert_eq!((first.generation.get(), other.generation.get()), generations);
            assert!(!first.root.has_css_class("active-tile"));
            assert!(other.root.has_css_class("active-tile"));
            assert_eq!(first_audio.volume(), 0.0);
            assert_eq!(other_audio.volume(), 0.65);
            view.set_volume(0.25);
            assert_eq!(first_audio.volume(), 0.0);
            assert_eq!(other_audio.volume(), 0.25);
            view.swap_tiles(0, 3);
            assert!(Rc::ptr_eq(&other, &view.tiles.borrow()[0]));
            assert!(other.selected.get(), "selection follows the dragged camera");
            assert!(other.root.has_css_class("active-tile"));
            assert_eq!(other_audio.volume(), 0.25);
            view.select_tile(1); // Empty tiles select too, and are silent.
            assert_eq!(other_audio.volume(), 0.0);
            view.select_tile(0);
            assert_eq!(other_audio.volume(), 0.25);
            other.attempted.set(true);
            view.toggle_selected();
            assert!(other.stopped.get());
            assert!(!other.attempted.get());
            view.refresh();
            assert!(other.stopped.get(), "catalog updates do not restart a stopped tile");
            view.set_active(false);
            assert_eq!(first_audio.volume(), 0.0);
            assert_eq!(other_audio.volume(), 0.0);
        }
        select(0);
        assert!(view.selected_preset().is_none());
        let first = view.tiles.borrow()[0].clone();
        view.assign(
            1,
            Some(Camera {
                key: "abcdef".into(),
                channel: 3,
            }),
        );
        view.select_tile(1);
        assert!(
            Rc::ptr_eq(&first, &view.tiles.borrow()[0]),
            "selection does not move equal tiles"
        );
        view.assign(1, None);
        select(3);
        assert_eq!(view.tiles.borrow().len(), 9);
        let camera = Camera {
            key: "abcdef".into(),
            channel: 8,
        };
        view.assign(8, Some(camera.clone()));
        let first = view.tiles.borrow()[0].clone();
        view.select_tile(8);
        assert!(Rc::ptr_eq(&first, &view.tiles.borrow()[0]));
        view.name.set_text("Nine cameras");
        view.save_preset();
        view.assign(8, None);
        load.emit_clicked();
        assert_eq!(view.config.borrow().slots[3][8], Some(camera));
        let restored = Config::load();
        assert_eq!(restored.selected, 3);
        assert_eq!(restored.slots[3], view.config.borrow().slots[3]);
        for layout in 0..4 {
            select(layout);
            let a = Camera { key: "abcdef".into(), channel: 1 };
            let b = Camera { key: "abcdef".into(), channel: 2 };
            view.assign(0, Some(a.clone()));
            view.assign(1, Some(b.clone()));
            let left = view.tiles.borrow()[0].clone();
            let right = view.tiles.borrow()[1].clone();
            assert_eq!(left.profile.get(), default_profile(layout, 0));
            assert_eq!(right.profile.get(), reoling::StreamProfile::Sub);
            left.hover(true);
            assert_eq!(left.controls.opacity(), 1.0);
            if left.profile.get() != reoling::StreamProfile::Main { left.quality.emit_clicked(); }
            assert_eq!(left.profile.get(), reoling::StreamProfile::Main);
            assert_eq!(left.quality.label().as_deref(), Some("Main"));
            let generations = (left.generation.get(), right.generation.get());
            assert!(view.drop_tile(&format!("reoling-tile:{}", left.id), 1));
            assert!(Rc::ptr_eq(&left, &view.tiles.borrow()[1]));
            assert!(Rc::ptr_eq(&right, &view.tiles.borrow()[0]));
            assert_eq!(right.profile.get(), default_profile(layout, 0));
            assert_eq!(right.quality.label().as_deref(), Some(if matches!(layout, 1 | 2) { "Main" } else { "Sub" }));
            let moved_profile = if matches!(layout, 1 | 2) {
                reoling::StreamProfile::Sub
            } else {
                reoling::StreamProfile::Main
            };
            assert_eq!(left.profile.get(), moved_profile);
            assert_eq!(left.quality.label().as_deref(), Some(if matches!(layout, 1 | 2) { "Sub" } else { "Main" }));
            assert_eq!((left.generation.get(), right.generation.get()), generations);
            assert_eq!(Config::load().slots[layout][0], Some(b));
            assert_eq!(Config::load().slots[layout][1], Some(a));
            assert_eq!(left.controls.opacity(), 0.0);
            left.hover(true);
            left.quality.emit_clicked();
            let toggled_profile = if matches!(layout, 1 | 2) {
                reoling::StreamProfile::Main
            } else {
                reoling::StreamProfile::Sub
            };
            assert_eq!(left.profile.get(), toggled_profile);
            assert_eq!(left.quality.label().as_deref(), Some(if matches!(layout, 1 | 2) { "Main" } else { "Sub" }));
            // A tile's stable id keeps working after a previous swap.
            assert!(view.drop_tile(&format!("reoling-tile:{}", left.id), 2));
            assert!(Rc::ptr_eq(&left, &view.tiles.borrow()[2]));
            assert!(view.config.borrow().slots[layout][1].is_none());
            assert!(!view.drop_tile("reoling-tile:invalid", 0));
            left.clear.emit_clicked();
            assert!(view.config.borrow().slots[layout][2].is_none());
        }
        assert_eq!(restored.slots[3].len(), 9);
        view.assign(8, None);
        view.set_active(true);
        view.set_active(false);
        assert!(!view.active.get());
    }
    #[test]
    #[ignore = "requires GTK, GStreamer and temporary XDG_CONFIG_HOME"]
    fn panned_releases_move_only_to_another_layout_tile() {
        let config_dir = std::env::var_os("XDG_CONFIG_HOME").unwrap();
        assert!(std::path::Path::new(&config_dir).starts_with(std::env::temp_dir()));
        gtk4::init().unwrap();
        gstreamer::init().unwrap();
        let view = MultiView::new(Box::new(|| (Vec::new(), Default::default())),
             Rc::new(|_, _, _| {}), Rc::new(|_, _, _| {}));
        view.config.borrow_mut().selected = 0;
        view.rebuild();
        view.assign(0, Some(Camera { key: "test".into(), channel: 0 }));
        view.assign(1, Some(Camera { key: "test".into(), channel: 1 }));
        let window = gtk4::Window::builder().default_width(900).default_height(600)
            .child(&view.root).build();
        window.present();
        let context = glib::MainContext::default();
        for _ in 0..100 {
            while context.pending() { context.iteration(false); }
            if view.grid.width() > 0 { break; }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let source = view.tiles.borrow()[0].clone();
        let other = view.tiles.borrow()[1].clone();
        let release_at = |target: &Tile| {
            let point = target.root.compute_point(source.video.widget(),
                &gtk4::graphene::Point::new(target.root.width() as f32 / 2.0,
                    target.root.height() as f32 / 2.0)).unwrap();
            view.drop_panned_tile(&source, f64::from(point.x()), f64::from(point.y()))
        };
        assert!(!release_at(&source), "same-tile releases remain pans");
        assert!(!view.drop_panned_tile(&source, -10000.0, -10000.0), "outside releases do not move tiles");
        assert!(release_at(&other));
        assert!(Rc::ptr_eq(&source, &view.tiles.borrow()[1]));
        assert!(Rc::ptr_eq(&other, &view.tiles.borrow()[0]));
        // Reallocate after reparenting so the next drop uses the new geometry.
        view.grid.allocate(view.grid.width(), view.grid.height(), -1, None);
        let empty = view.tiles.borrow()[2].clone();
        assert!(release_at(&empty));
        assert!(Rc::ptr_eq(&source, &view.tiles.borrow()[2]));
        assert!(view.config.borrow().slots[0][1].is_none());
        window.close();
    }

    #[test]
    fn layouts_cover_every_cell_without_overlap() {
        for (layout, n, count) in [(0, 2, 4), (1, 3, 6), (2, 4, 8), (3, 3, 9), (4, 1, 1)] {
            let rects = cells(layout);
            assert_eq!(rects.len(), count);
            let mut seen = std::collections::HashSet::new();
            for (x, y, w, h) in rects {
                for col in x..x + w {
                    for row in y..y + h {
                        assert!(col < n && row < n);
                        assert!(seen.insert((col, row)));
                    }
                }
            }
            assert_eq!(seen.len(), (n * n) as usize);
        }
    }
    #[test]
    fn config_round_trip_keeps_empty_tiles_and_layout_specific_presets() {
        let mut c = Config::default();
        c.selected = 2;
        c.configured = [true; NAMES.len()];
        c.slots[2][3] = Some(Camera {
            key: "abcdef".into(),
            channel: 7,
        });
        c.presets.push(Preset {
            name: "Garden".into(),
            layout: 2,
            slots: c.slots[2].clone(),
        });
        c.presets.push(Preset {
            name: "Garden".into(),
            layout: 0,
            slots: c.slots[0].clone(),
        });
        let restored = Config::from_file(&c.file());
        assert_eq!(restored.selected, 2);
        assert_eq!(restored.slots, c.slots);
        assert_eq!(restored.configured, c.configured);
        assert_eq!(restored.presets.len(), 2);
        assert_eq!(restored.presets[0].slots, c.slots[2]);
    }
    #[test]
    fn malformed_assignments_are_empty_and_slot_counts_are_bounded() {
        assert_eq!(
            decode_slots("bad,abcdef:256,abcdef:1", 0),
            vec![
                None,
                None,
                Some(Camera {
                    key: "abcdef".into(),
                    channel: 1
                }),
                None
            ]
        );
        assert_eq!(decode_slots(&"abcdef:1,".repeat(30), 2).len(), 8);
    }
}
