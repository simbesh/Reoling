//! Local multi-camera layouts. Each occupied tile owns an independent session.
use super::{
    audio::AudioOutput,
    bridge::{self, DeviceEvent, DeviceLink, UidTransport},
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
const NAMES: [&str; 4] = [
    "2×2 equal tiles",
    "Large + five",
    "Large + seven",
    "3×3 equal tiles",
];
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
            selected: 0,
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
            .unwrap_or(0)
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

pub fn drag_source(widget: &impl IsA<gtk4::Widget>, key: &str, channel: u8) {
    let source = gtk4::DragSource::new();
    source.set_actions(gdk::DragAction::COPY);
    let value = Camera {
        key: key.into(),
        channel,
    }
    .encode();
    source.connect_prepare(move |_, _, _| Some(gdk::ContentProvider::for_value(&value.to_value())));
    widget.add_controller(source);
}
type StreamStatus = Rc<dyn Fn(u64, &str, Option<Status>)>;
type StreamAlarms = Rc<dyn Fn(u64, &str, &[reoling::AlarmUpdate])>;

struct Tile {
    id: u64,
    on_status: StreamStatus,
    on_alarms: StreamAlarms,
    index: Cell<usize>,
    root: GtkBox,
    video: Rc<VideoView>,
    title: gtk4::Label,
    status: gtk4::Label,
    assigned: RefCell<Option<Camera>>,
    link: RefCell<Option<DeviceLink>>,
    generation: Cell<u64>,
    attempted: Cell<bool>,
}
impl Tile {
    fn report(&self, status: Option<Status>) {
        if let Some(camera) = self.assigned.borrow().as_ref() {
            (self.on_status)(self.id, &camera.key, status);
        }
    }
    fn stop(&self) {
        self.report(None);
        self.generation.set(self.generation.get() + 1);
        self.attempted.set(false);
        self.link.borrow_mut().take();
        self.video.reset();
    }
    fn start(
        self: &Rc<Self>,
        device: Device,
        camera: Camera,
        password: Option<String>,
        transport: UidTransport,
    ) {
        self.stop();
        self.attempted.set(true);
        let generation = self.generation.get();
        self.status.set_text("Connecting…");
        self.report(Some(Status::Connecting));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let password = match password {
                Some(p) => Some(p),
                None => secrets::lookup(device.key.clone()).await,
            };
            let Some(tile) = weak.upgrade().filter(|t| t.generation.get() == generation) else {
                return;
            };
            let Some(password) = password else {
                tile.status
                    .set_text("Use the device menu to log in, then Retry streams");
                tile.report(Some(Status::LoginNeeded("No saved password".into())));
                return;
            };
            let (tx, mut rx) = tokio::sync::mpsc::channel::<bridge::SinkRequest>(1);
            let (replay_tx, _replay_rx) = tokio::sync::mpsc::channel(1);
            let link = bridge::spawn_device(
                device.target,
                device.username,
                password,
                transport,
                tx,
                replay_tx,
                Arc::new(AudioOutput::new(0.0)),
            );
            let events = link.events.clone();
            *tile.link.borrow_mut() = Some(link);
            let profile = device
                .channels
                .iter()
                .find(|c| c.channel_id == camera.channel)
                .and_then(|c| c.streams.last())
                .copied()
                .unwrap_or(reoling::StreamProfile::Sub);
            let weak_sink = weak.clone();
            glib::spawn_future_local(async move {
                while let Some((codec, reply)) = rx.recv().await {
                    let Some(t) = weak_sink
                        .upgrade()
                        .filter(|t| t.generation.get() == generation)
                    else {
                        break;
                    };
                    let _ = reply.send(t.video.ensure_sink_for(codec));
                }
            });
            drop(tile);
            let mut ended = false;
            while let Ok(event) = events.recv().await {
                let Some(t) = weak.upgrade().filter(|t| t.generation.get() == generation) else {
                    break;
                };
                match event {
                    DeviceEvent::Alarms(alarms) => (t.on_alarms)(t.id, &camera.key, &alarms),
                    DeviceEvent::Channels(channels) => {
                        let offline: Vec<_> = channels.iter().filter(|c| !c.online).map(|c| reoling::AlarmUpdate {
                            channel_id: c.channel_id, states: [Some(false); 5],
                        }).collect();
                        (t.on_alarms)(t.id, &camera.key, &offline);
                    }
                    DeviceEvent::Connected(_) => {
                        t.report(Some(Status::Connected));
                        if let Some(link) = t.link.borrow().as_ref() {
                            link.play(camera.channel, profile);
                        }
                    }
                    DeviceEvent::Playing => {
                        t.status.set_text("");
                        t.report(Some(Status::Streaming));
                    }
                    DeviceEvent::LoginRejected => {
                        t.status.set_text("Login rejected; update login in sidebar");
                        t.report(Some(Status::LoginNeeded("Login rejected".into())));
                        t.link.borrow_mut().take();
                        ended = true;
                        break;
                    }
                    DeviceEvent::Lost(reason) | DeviceEvent::PlayFailed(reason) => {
                        t.status.set_text(&reason);
                        t.report(Some(Status::Failed(reason)));
                        t.link.borrow_mut().take();
                        ended = true;
                        break;
                    }
                    _ => {}
                }
            }
            if !ended {
                if let Some(t) = weak.upgrade().filter(|t| t.generation.get() == generation) {
                    t.status.set_text("Connection ended; Retry streams");
                    t.report(Some(Status::Failed("Connection ended".into())));
                    t.link.borrow_mut().take();
                }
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
    on_status: StreamStatus,
    on_alarms: StreamAlarms,
    pub root: GtkBox,
    grid: gtk4::Grid,
    config: RefCell<Config>,
    tiles: RefCell<Vec<Rc<Tile>>>,
    pub active: Cell<bool>,
    pending_fill: Cell<bool>,
    catalog: Catalog,
    transport: UidTransport,
    preset: gtk4::DropDown,
    name: gtk4::Entry,
    notice: gtk4::Label,
}
impl MultiView {
    pub fn new(catalog: Catalog, transport: UidTransport, on_status: StreamStatus, on_alarms: StreamAlarms) -> Rc<Self> {
        let config = Config::load();
        let root = GtkBox::new(Orientation::Vertical, 6);
        let bar = GtkBox::new(Orientation::Horizontal, 6);
        let layouts = GtkBox::new(Orientation::Horizontal, 0);
        layouts.add_css_class("linked");
        let buttons: Vec<_> = [0, 3, 1, 2]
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
        bar.append(&layouts);
        bar.append(&configure);
        bar.append(&retry);
        root.append(&bar);
        let presets = GtkBox::new(Orientation::Horizontal, 6);
        let preset = gtk4::DropDown::from_strings(&["No saved presets"]);
        let load = gtk4::Button::with_label("Load preset");
        let name = gtk4::Entry::new();
        name.set_placeholder_text(Some("Preset name"));
        let save = gtk4::Button::with_label("Save preset");
        let delete = gtk4::Button::with_label("Delete preset");
        for child in [
            preset.clone().upcast::<gtk4::Widget>(),
            load.clone().upcast(),
            name.clone().upcast(),
            save.clone().upcast(),
            delete.clone().upcast(),
        ] {
            presets.append(&child);
        }
        root.append(&presets);
        let notice = gtk4::Label::new(Some(
            "Configure a layout, then drag cameras from the sidebar onto tiles.",
        ));
        notice.set_wrap(true);
        root.append(&notice);
        let grid = gtk4::Grid::new();
        let css = gtk4::CssProvider::new();
        css.load_from_data(
            ".multi-view-tile { background-color: mix(@theme_bg_color, white, 0.10); border-radius: 0; }",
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
        let this = Rc::new(Self {
            on_status,
            on_alarms,
            root,
            grid,
            config: RefCell::new(config),
            tiles: RefCell::new(vec![]),
            active: Cell::new(false),
            pending_fill: Cell::new(false),
            catalog,
            transport,
            preset,
            name,
            notice,
        });
        for (index, button) in buttons {
            let w = Rc::downgrade(&this);
            button.connect_toggled(move |button| {
                if button.is_active() {
                    if let Some(m) = w.upgrade() {
                        m.pending_fill.set(false);
                        m.config.borrow_mut().selected = index;
                        m.save();
                        m.rebuild();
                    }
                }
            });
        }
        let w = Rc::downgrade(&this);
        configure.connect_clicked(move |_| { if let Some(m)=w.upgrade() { let i=m.config.borrow().selected; if !m.config.borrow().configured[i] { m.pending_fill.set(true); m.refresh(); } else { m.notice.set_text("Drag a camera onto a tile to replace it. × clears it. Changes are remembered automatically."); } } });
        let w = Rc::downgrade(&this);
        retry.connect_clicked(move |_| {
            if let Some(m) = w.upgrade() {
                m.rebuild();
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
    pub fn refresh(self: &Rc<Self>) {
        if !self.active.get() {
            return;
        }
        let (devices, passwords) = (self.catalog)();
        if self.pending_fill.get() {
            if devices.is_empty() {
                self.notice
                    .set_text("Waiting for devices and channel lists…");
                return;
            }
            let mut cameras = vec![];
            for d in &devices {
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
                return;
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
            if tile.attempted.get() {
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
                    self.transport,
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
        *tile.assigned.borrow_mut() = camera;
        tile.title.set_text(&format!("Tile {}", index + 1));
        tile.status.set_text(if tile.assigned.borrow().is_some() {
            "Waiting…"
        } else {
            "Drop camera here"
        });
        self.refresh();
    }
    fn promote(&self, index: usize) {
        let mut config = self.config.borrow_mut();
        let layout = config.selected;
        if !matches!(layout, 1 | 2)
            || index == 0
            || index >= config.slots[layout].len()
            || config.slots[layout][index].is_none()
        {
            return;
        }
        config.slots[layout].swap(0, index);
        config.configured[layout] = true;
        drop(config);
        self.pending_fill.set(false);
        // Move the existing widgets and sessions, keeping streams playing.
        // Callbacks read each tile's current index after every swap.
        let mut tiles = self.tiles.borrow_mut();
        self.grid.remove(&tiles[0].root);
        self.grid.remove(&tiles[index].root);
        tiles.swap(0, index);
        let positions = cells(layout);
        for i in [0, index] {
            tiles[i].index.set(i);
            if tiles[i].assigned.borrow().is_none() {
                tiles[i].title.set_text(&format!("Tile {}", i + 1));
            }
            let (x, y, w, h) = positions[i];
            self.grid.attach(&tiles[i].root, x, y, w, h);
        }
        drop(tiles);
        self.save();
    }

    fn rebuild(self: &Rc<Self>) {
        self.tiles.borrow_mut().clear();
        while let Some(child) = self.grid.first_child() {
            self.grid.remove(&child);
        }
        let c = self.config.borrow();
        let layout = c.selected;
        let slots = c.slots[layout].clone();
        drop(c);
        for (index, (x, y, w, h)) in cells(layout).into_iter().enumerate() {
            let root = GtkBox::new(Orientation::Vertical, 2);
            root.add_css_class("multi-view-tile");
            root.set_hexpand(true);
            root.set_vexpand(true);
            let header = GtkBox::new(Orientation::Horizontal, 2);
            let title = gtk4::Label::new(Some(&format!("Tile {}", index + 1)));
            title.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            title.set_hexpand(true);
            let clear = gtk4::Button::with_label("×");
            header.append(&title);
            header.append(&clear);
            root.append(&header);
            let video = Rc::new(VideoView::new());
            video.widget().set_hexpand(true);
            video.widget().set_vexpand(true);
            let overlay = gtk4::Overlay::new();
            overlay.set_child(Some(video.widget()));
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
                id: rand::random(),
                on_status: Rc::clone(&self.on_status),
                on_alarms: Rc::clone(&self.on_alarms),
                index: Cell::new(index),
                root,
                video,
                title,
                status,
                assigned: RefCell::new(slots[index].clone()),
                link: RefCell::new(None),
                generation: Cell::new(0),
                attempted: Cell::new(false),
            });
            let weak = Rc::downgrade(self);
            let weak_tile = Rc::downgrade(&tile);
            clear.connect_clicked(move |_| {
                if let (Some(m), Some(tile)) = (weak.upgrade(), weak_tile.upgrade()) {
                    m.assign(tile.index.get(), None);
                }
            });
            for target in [
                tile.video.widget().clone().upcast::<gtk4::Widget>(),
                tile.title.clone().upcast(),
            ] {
                let click = gtk4::GestureClick::new();
                click.set_button(1);
                let weak = Rc::downgrade(self);
                let weak_tile = Rc::downgrade(&tile);
                // A pan claims the sequence, cancelling this click. The
                // remove button has its own handler and never promotes.
                click.connect_released(move |_, presses, _, _| {
                    if presses == 1 {
                        if let (Some(m), Some(tile)) = (weak.upgrade(), weak_tile.upgrade()) {
                            m.promote(tile.index.get());
                        }
                    }
                });
                target.add_controller(click);
            }
            let drop = gtk4::DropTarget::new(String::static_type(), gdk::DragAction::COPY);
            let weak = Rc::downgrade(self);
            let weak_tile = Rc::downgrade(&tile);
            drop.connect_drop(move |_, v, _, _| {
                let Some(m) = weak.upgrade() else {
                    return false;
                };
                let Some(camera) = v.get::<String>().ok().and_then(|s| Camera::decode(&s)) else {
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
        self.refresh_presets();
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
            UidTransport::Udp,
            Rc::new(move |id, key, status| {
                received.borrow_mut().push((id, key.to_string(), status))
            }),
            Rc::new(|_, _, _| {}),
        );
        let group = view.root.first_child().unwrap().first_child().unwrap();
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
        let clear = view.tiles.borrow()[0]
            .root
            .first_child()
            .unwrap()
            .last_child()
            .unwrap()
            .downcast::<gtk4::Button>()
            .unwrap();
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
        let preset_bar = view.root.first_child().unwrap().next_sibling().unwrap();
        let load = preset_bar
            .first_child()
            .unwrap()
            .next_sibling()
            .unwrap()
            .downcast::<gtk4::Button>()
            .unwrap();
        load.emit_clicked();
        assert_eq!(view.config.borrow().slots[2][0], Some(camera));
        let restored = Config::load();
        assert_eq!(restored.selected, 2);
        assert_eq!(restored.slots, view.config.borrow().slots);
        for layout in [1, 2] {
            select(layout);
            let large_camera = Camera {
                key: "abcdef".into(),
                channel: 1,
            };
            let small_camera = Camera {
                key: "abcdef".into(),
                channel: 2,
            };
            view.assign(0, Some(large_camera.clone()));
            view.assign(3, Some(small_camera.clone()));
            let large = view.tiles.borrow()[0].clone();
            let small = view.tiles.borrow()[3].clone();
            let untouched = view.tiles.borrow()[1].clone();
            let generations = (large.generation.get(), small.generation.get());
            // Exercise the title click handler, including its changing index.
            let controllers = small.title.observe_controllers();
            let click = (0..controllers.n_items())
                .filter_map(|i| controllers.item(i))
                .find_map(|c| c.downcast::<gtk4::GestureClick>().ok())
                .unwrap();
            click.emit_by_name::<()>("released", &[&1i32, &0.0f64, &0.0f64]);
            assert!(Rc::ptr_eq(&small, &view.tiles.borrow()[0]));
            assert!(Rc::ptr_eq(&large, &view.tiles.borrow()[3]));
            assert!(Rc::ptr_eq(&untouched, &view.tiles.borrow()[1]));
            assert_eq!(
                (large.generation.get(), small.generation.get()),
                generations
            );
            assert_eq!(Config::load().slots[layout as usize][0], Some(small_camera));
            assert_eq!(
                view.config.borrow().slots[layout as usize][3],
                Some(large_camera)
            );
            click.emit_by_name::<()>("released", &[&1i32, &0.0f64, &0.0f64]);
            assert!(
                Rc::ptr_eq(&small, &view.tiles.borrow()[0]),
                "large tile click is a no-op"
            );
            // Clear follows the moved widget, rather than its original slot.
            large
                .root
                .first_child()
                .unwrap()
                .last_child()
                .unwrap()
                .downcast::<gtk4::Button>()
                .unwrap()
                .emit_clicked();
            assert!(view.config.borrow().slots[layout as usize][3].is_none());
            view.promote(3);
            assert!(
                Rc::ptr_eq(&small, &view.tiles.borrow()[0]),
                "empty tile cannot promote"
            );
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
        view.promote(1);
        assert!(
            Rc::ptr_eq(&first, &view.tiles.borrow()[0]),
            "equal tiles do not promote"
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
        view.promote(8);
        assert!(Rc::ptr_eq(&first, &view.tiles.borrow()[0]));
        view.name.set_text("Nine cameras");
        view.save_preset();
        view.assign(8, None);
        load.emit_clicked();
        assert_eq!(view.config.borrow().slots[3][8], Some(camera));
        let restored = Config::load();
        assert_eq!(restored.selected, 3);
        assert_eq!(restored.slots[3], view.config.borrow().slots[3]);
        assert_eq!(restored.slots[3].len(), 9);
        view.assign(8, None);
        view.set_active(true);
        view.set_active(false);
        assert!(!view.active.get());
    }
    #[test]
    fn layouts_cover_every_cell_without_overlap() {
        for (layout, n, count) in [(0, 2, 4), (1, 3, 6), (2, 4, 8), (3, 3, 9)] {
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
