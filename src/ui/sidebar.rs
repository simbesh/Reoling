//! The device list: one card per device with its connection status. A device
//! with several channels (NVR / Home Hub) unfolds to list them by name; a
//! click on a channel, or on the card of a single camera, plays it. Colours
//! are whatever the active theme gives the standard `success`/`warning`/
//! `error`/`dim-label` classes.

use crate::ui::device_store::Device;
use super::detections::{Alarms, Icons, Source};
use std::time::{Duration, Instant};
use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, Button, Frame, GestureClick, Label, ListBox, ListBoxRow, MenuButton,
    Orientation, Popover, ScrolledWindow, SelectionMode, ToggleButton,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Streaming,
    Connecting,
    Connected,
    /// Could not connect (or the connection dropped); the reason is the
    /// tooltip.
    Failed(String),
    /// No usable password.
    LoginNeeded(String),
}

#[derive(Default)]
struct ConnectionStatuses {
    control: HashMap<String, Status>,
    streams: HashMap<u64, (String, Status)>,
}

impl ConnectionStatuses {
    fn displayed(&self, key: &str) -> Status {
        self.control.get(key).into_iter()
            .chain(self.streams.values().filter(|(k, _)| k == key).map(|(_, s)| s))
            .max_by_key(|s| match s {
                Status::Streaming => 4,
                Status::Connected => 3,
                Status::Connecting => 2,
                Status::LoginNeeded(_) => 1,
                Status::Failed(_) => 0,
            }).cloned().unwrap_or_else(|| Status::Failed("Not connected".into()))
    }
}

#[cfg(test)]
mod status_tests {
    use super::*;

    #[test]
    fn streaming_survives_control_connection_failure_and_other_tile_failure() {
        let mut statuses = ConnectionStatuses::default();
        statuses.control.insert("camera".into(), Status::Failed("Idle connection closed".into()));
        statuses.streams.insert(1, ("camera".into(), Status::Streaming));
        statuses.streams.insert(2, ("camera".into(), Status::Failed("Stream failed".into())));
        assert_eq!(statuses.displayed("camera"), Status::Streaming);
        statuses.control.insert("camera".into(), Status::LoginNeeded("Log in".into()));
        assert_eq!(statuses.displayed("camera"), Status::Streaming);
        statuses.streams.remove(&2);
        assert_eq!(statuses.displayed("camera"), Status::Streaming);
        statuses.streams.remove(&1);
        assert_eq!(statuses.displayed("camera"), Status::LoginNeeded("Log in".into()));
    }

    #[test]
    fn tile_statuses_are_per_device_and_fall_back_to_the_control_connection() {
        let mut statuses = ConnectionStatuses::default();
        statuses.control.insert("one".into(), Status::Connected);
        statuses.streams.insert(1, ("one".into(), Status::Streaming));
        statuses.streams.insert(2, ("two".into(), Status::Connecting));
        assert_eq!(statuses.displayed("one"), Status::Streaming);
        assert_eq!(statuses.displayed("two"), Status::Connecting);
        statuses.streams.remove(&1);
        assert_eq!(statuses.displayed("one"), Status::Connected);
        statuses.streams.insert(2, ("two".into(), Status::Failed("Connection lost".into())));
        assert_eq!(statuses.displayed("two"), Status::Failed("Connection lost".into()));
    }

    #[test]
    #[ignore = "requires a GTK display"]
    fn live_icons_follow_channels_and_connection_lifetimes() {
        gtk4::init().unwrap();
        let sidebar = Sidebar::new(Handlers {
            on_trial: Box::new(|_| {}), on_add: Box::new(|| {}), on_select: Box::new(|_| {}), on_channel: Box::new(|_, _| {}),
            on_settings: Box::new(|_| {}), on_relogin: Box::new(|_| {}), on_remove: Box::new(|_| {}),
        });
        let mut device = Device::new(crate::ui::bridge::ConnectTarget::Ip {
            addr: "127.0.0.1".parse().unwrap(), port: 9000,
        });
        device.name = "Driveway".into();
        let key = device.key.clone();
        sidebar.add_device(&device);
        sidebar.set_stream_status(42, &key, Some(Status::Streaming));
        let all = reoling::AlarmUpdate { channel_id: 0, states: [Some(true); 5] };
        sidebar.set_alarms(&key, Source::Tile(42), &[all.clone()]);
        // An idle control connection failing must not clear the tile's icons.
        sidebar.set_status(&key, &Status::Failed("Idle connection closed".into()));
        assert!(sidebar.cards.borrow()[&key].alarms.root.is_visible());
        let mut hub = device.clone();
        hub.key = "hub".into(); hub.name = "Home Hub".into(); hub.multi_channel = true;
        sidebar.add_device(&hub);
        sidebar.set_status("hub", &Status::Connected);
        let channels = [0, 1].map(|channel_id| reoling::ChannelInfo {
            channel_id, name: if channel_id == 0 { "Front garden" } else { "Nursery" }.into(),
            online: true, streams: vec![], uid: None,
        });
        sidebar.set_channels("hub", &channels, 0);
        sidebar.cards.borrow()["hub"].unfold.set_active(true);
        sidebar.set_alarms("hub", Source::Control, &[
            reoling::AlarmUpdate { channel_id: 0, states: [Some(true), Some(true), Some(false), Some(true), Some(false)] },
            reoling::AlarmUpdate { channel_id: 1, states: [Some(false), Some(false), Some(false), Some(false), Some(true)] },
        ]);
        sidebar.set_channels("hub", &channels, 0); // A name refresh preserves alarms.
        assert!(sidebar.cards.borrow()["hub"].channel_alarms.borrow()[&1].root.is_visible());

        // Keep the sidebar narrow even when a tiling window manager gives
        // the test window the whole screen.
        sidebar.widget().set_halign(gtk4::Align::Start);
        sidebar.widget().set_size_request(280, -1);
        let window = gtk4::Window::builder().default_width(280).default_height(330).child(sidebar.widget()).build();
        window.present();
        let context = glib::MainContext::default();
        for _ in 0..30 {
            while context.pending() { context.iteration(false); }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(sidebar.widget().width(), 280, "icons must fit the sidebar");
        if let Ok(path) = std::env::var("REOLING_TEST_SNAPSHOT") {
            let paintable = gtk4::WidgetPaintable::new(Some(sidebar.widget()));
            let snapshot = gtk4::Snapshot::new();
            let (w, h) = (sidebar.widget().width(), sidebar.widget().height());
            paintable.snapshot(&snapshot, f64::from(w), f64::from(h));
            let node = snapshot.to_node().unwrap();
            let renderer = gtk4::gsk::CairoRenderer::new();
            renderer.realize(None::<&gtk4::gdk::Surface>).unwrap();
            let texture = renderer.render_texture(&node, None);
            texture.save_to_png(path).unwrap();
            renderer.unrealize();
        }
        sidebar.set_stream_status(42, &key, None);
        assert!(!sidebar.cards.borrow()[&key].alarms.root.is_visible());
        let mut offline = channels.clone(); offline[1].online = false;
        sidebar.set_channels("hub", &offline, 0);
        assert_eq!(sidebar.alarms.borrow().visible("hub", Some(1), Instant::now()), [false; 5]);
        sidebar.set_status("hub", &Status::Failed("Disconnected".into()));
        assert!(!sidebar.cards.borrow()["hub"].alarms.root.is_visible());
        sidebar.remove_device("hub");
        sidebar.set_alarms("hub", Source::Tile(2), &[all]); // A late report cannot recreate a removed device.
        assert_eq!(sidebar.alarms.borrow().visible("hub", None, Instant::now()), [false; 5]);
        window.close();
    }
}

type ChannelHandler = Box<dyn Fn(&str, u8)>;

pub struct Handlers {
    pub on_add: Box<dyn Fn()>,
    /// Click on the card itself.
    pub on_select: Box<dyn Fn(&str)>,
    /// Click on one of its channels.
    pub on_channel: ChannelHandler,
    /// "Device settings…" in the card's menu.
    pub on_settings: Box<dyn Fn(&str)>,
    pub on_relogin: Box<dyn Fn(&str)>,
    pub on_remove: Box<dyn Fn(&str)>,
    /// "Try other live view requests…" in the card's menu.
    pub on_trial: Box<dyn Fn(&str)>,
}

struct Card {
    alarms: Icons,
    channel_alarms: RefCell<HashMap<u8, Icons>>,
    row: ListBoxRow,
    name: Label,
    dot: Label,
    status: Label,
    /// The menu's "Device settings…" entry, sensitive only while the
    /// device is connected.
    settings: Button,
    /// The menu's "Try other live view requests…" entry: shown while the
    /// diagnostic log is on, sensitive after the device refused live view.
    trial: Button,
    unfold: ToggleButton,
    channel_list: GtkBox,
    /// The channel buttons, in list order, with their channel numbers.
    channel_buttons: Rc<RefCell<Vec<(u8, ToggleButton)>>>,
    /// The channel being watched (or last watched): what the folded list
    /// shows.
    current: Rc<Cell<u8>>,
}

/// Folded, only the current channel shows; unfolded, all of them.
fn show_channels(buttons: &[(u8, ToggleButton)], unfolded: bool, current: u8) {
    let shown = if buttons.iter().any(|(id, _)| *id == current) {
        Some(current)
    } else {
        buttons.first().map(|(id, _)| *id)
    };
    for (id, button) in buttons {
        button.set_visible(unfolded || Some(*id) == shown);
    }
    if std::env::var("REOLING_DEBUG_UI").is_ok() {
        eprintln!(
            "UI show_channels: {} buttons, unfolded={unfolded} current={current} shown={shown:?}",
            buttons.len()
        );
    }
}

pub struct Sidebar {
    alarms: RefCell<Alarms>,
    root: GtkBox,
    list: ListBox,
    cards: RefCell<HashMap<String, Card>>,
    statuses: RefCell<ConnectionStatuses>,
    handlers: Handlers,
    /// Whether the cards' menus show the trial entry (see `set_trials_shown`).
    trials_shown: Cell<bool>,
}

/// The connected dot in the theme's accent colour. The colour is the
/// theme's own named one, not ours.
///
/// A card's menu is a child of its row, and Mint-Y (Linux Mint 22) colours every flat button inside a selected row
/// white (`row:selected button.flat`), the menu's entries included: white on the menu's white. The entries
/// therefore name the theme's ordinary text colour, and its dimmed one while they cannot be used.
const DOT_CSS: &str = ".status-connected { color: @theme_selected_bg_color; } \
                       popover.card-menu button, popover.card-menu button label { color: @theme_fg_color; } \
                       popover.card-menu button:disabled, popover.card-menu button:disabled label \
                       { color: @insensitive_fg_color; }";

impl Sidebar {
    pub fn new(handlers: Handlers) -> Rc<Self> {
        let root = GtkBox::new(Orientation::Vertical, 8);
        root.set_size_request(260, -1);

        let head = GtkBox::new(Orientation::Horizontal, 8);
        head.set_margin_top(8);
        head.set_margin_start(12);
        head.set_margin_end(8);
        let title = Label::new(Some("Devices"));
        title.add_css_class("title-4");
        title.set_hexpand(true);
        title.set_halign(gtk4::Align::Start);
        let add = Button::from_icon_name("list-add-symbolic");
        add.set_tooltip_text(Some("Add device"));
        add.add_css_class("flat");
        head.append(&title);
        head.append(&add);
        root.append(&head);

        let provider = gtk4::CssProvider::new();
        provider.load_from_data(DOT_CSS);
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        let list = ListBox::new();
        list.set_selection_mode(SelectionMode::Single);
        list.add_css_class("navigation-sidebar");
        let scroller = ScrolledWindow::builder().vexpand(true).child(&list).build();
        scroller.set_hscrollbar_policy(gtk4::PolicyType::Never);
        root.append(&scroller);

        let this = Rc::new(Self { root, list, cards: RefCell::new(HashMap::new()), statuses: RefCell::new(ConnectionStatuses::default()), alarms: RefCell::new(Alarms::default()), handlers, trials_shown: Cell::new(false) });

        let weak = Rc::downgrade(&this);
        glib::timeout_add_local(Duration::from_millis(250), move || {
            let Some(sidebar) = weak.upgrade() else { return glib::ControlFlow::Break };
            let now = Instant::now();
            for (key, card) in sidebar.cards.borrow().iter() {
                sidebar.render_alarms(key, card, now);
            }
            glib::ControlFlow::Continue
        });

        let weak = Rc::downgrade(&this);
        add.connect_clicked(move |_| {
            if let Some(s) = weak.upgrade() {
                (s.handlers.on_add)();
            }
        });
        this
    }

    pub fn widget(&self) -> &GtkBox {
        &self.root
    }

    pub fn add_device(self: &Rc<Self>, device: &Device) {
        let row = ListBoxRow::new();
        row.set_activatable(false);

        let card = GtkBox::new(Orientation::Vertical, 4);
        card.set_margin_top(6);
        card.set_margin_bottom(6);
        card.set_margin_start(8);
        card.set_margin_end(8);

        // Header and status: a click anywhere on them selects the device.
        let head = GtkBox::new(Orientation::Vertical, 4);
        let title_row = GtkBox::new(Orientation::Horizontal, 4);
        let unfold = ToggleButton::new();
        unfold.set_icon_name("pan-end-symbolic");
        unfold.add_css_class("flat");
        unfold.set_tooltip_text(Some("Channels"));
        unfold.set_visible(false);
        let name = Label::new(Some(&device.name));
        name.add_css_class("heading");
        name.set_halign(gtk4::Align::Start);
        name.set_hexpand(true);
        name.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        title_row.append(&name);

        let menu = MenuButton::new();
        menu.set_icon_name("emblem-system-symbolic");
        menu.add_css_class("flat");
        let popover = Popover::new();
        popover.add_css_class("card-menu");
        let menu_box = GtkBox::new(Orientation::Vertical, 2);
        let settings = Button::with_label("Device settings…");
        let relogin = Button::with_label("Change login…");
        let remove = Button::with_label("Remove device");
        let trial = Button::with_label("Try other live view requests…");
        trial.add_css_class("flat");
        trial.set_sensitive(false);
        trial.set_visible(self.trials_shown.get());
        trial.set_tooltip_text(Some(
            "Asks the camera for live video in the other ways Reoling knows and writes the answers to the \
             diagnostic log",
        ));
        settings.add_css_class("flat");
        settings.set_sensitive(false);
        settings.set_tooltip_text(Some("The settings of a connected device"));
        relogin.add_css_class("flat");
        remove.add_css_class("flat");
        menu_box.append(&settings);
        menu_box.append(&relogin);
        menu_box.append(&trial);
        menu_box.append(&remove);
        popover.set_child(Some(&menu_box));
        menu.set_popover(Some(&popover));
        title_row.append(&menu);
        head.append(&title_row);

        let status_row = GtkBox::new(Orientation::Horizontal, 6);
        let dot = Label::new(Some("●"));
        let status = Label::new(None);
        status.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        status.set_halign(gtk4::Align::Start);
        status.set_hexpand(true);
        let alarms = Icons::new();
        status_row.append(&dot);
        status_row.append(&status);
        status_row.append(&alarms.root);
        head.append(&status_row);
        card.append(&head);

        // The channels, with the fold arrow beside them.
        let channel_list = GtkBox::new(Orientation::Vertical, 2);
        channel_list.set_hexpand(true);
        let channel_area = GtkBox::new(Orientation::Horizontal, 4);
        channel_area.append(&channel_list);
        unfold.set_valign(gtk4::Align::Start);
        channel_area.append(&unfold);
        card.append(&channel_area);
        let channel_buttons: Rc<RefCell<Vec<(u8, ToggleButton)>>> = Rc::default();
        let current = Rc::new(Cell::new(device.channel));

        let frame = Frame::new(None);
        frame.set_child(Some(&card));
        frame.set_margin_top(4);
        frame.set_margin_bottom(4);
        row.set_child(Some(&frame));
        if !device.multi_channel { super::multi_view::drag_source(&frame, &device.key, device.channel, &name); }
        self.list.append(&row);

        let key = device.key.clone();
        let weak = Rc::downgrade(self);
        let click = GestureClick::new();
        click.connect_released(move |_, _, _, _| {
            if let Some(s) = weak.upgrade() {
                (s.handlers.on_select)(&key);
            }
        });
        head.add_controller(click);

        let (buttons, watched) = (Rc::clone(&channel_buttons), Rc::clone(&current));
        unfold.connect_toggled(move |t| {
            show_channels(&buttons.borrow(), t.is_active(), watched.get());
            t.set_icon_name(if t.is_active() { "pan-down-symbolic" } else { "pan-end-symbolic" });
        });

        let key = device.key.clone();
        let weak = Rc::downgrade(self);
        let pop = popover.clone();
        settings.connect_clicked(move |_| {
            pop.popdown();
            if let Some(s) = weak.upgrade() {
                (s.handlers.on_settings)(&key);
            }
        });
        let key = device.key.clone();
        let weak = Rc::downgrade(self);
        let pop = popover.clone();
        relogin.connect_clicked(move |_| {
            pop.popdown();
            if let Some(s) = weak.upgrade() {
                (s.handlers.on_relogin)(&key);
            }
        });
        let key = device.key.clone();
        let weak = Rc::downgrade(self);
        let pop = popover.clone();
        trial.connect_clicked(move |_| {
            pop.popdown();
            if let Some(s) = weak.upgrade() {
                (s.handlers.on_trial)(&key);
            }
        });
        let key = device.key.clone();
        let weak = Rc::downgrade(self);
        remove.connect_clicked(move |_| {
            if let Some(s) = weak.upgrade() {
                (s.handlers.on_remove)(&key);
            }
        });

        self.cards.borrow_mut().insert(
            device.key.clone(),
            Card {
                alarms,
                channel_alarms: RefCell::new(HashMap::new()),
                row,
                name,
                dot,
                status,
                settings,
                trial,
                unfold,
                channel_list,
                channel_buttons,
                current,
            },
        );
        self.set_status(&device.key, &Status::Failed("Not connected yet".to_string()));
    }

    pub fn remove_device(&self, key: &str) {
        self.alarms.borrow_mut().remove(key);
        self.statuses.borrow_mut().control.remove(key);
        self.statuses.borrow_mut().streams.retain(|_, (k, _)| k != key);
        if let Some(card) = self.cards.borrow_mut().remove(key) {
            self.list.remove(&card.row);
        }
    }

    /// Highlights the device's card (the one being watched).
    pub fn select(&self, key: &str) {
        if let Some(card) = self.cards.borrow().get(key) {
            self.list.select_row(Some(&card.row));
        }
    }

    pub fn set_name(&self, key: &str, name: &str) {
        if let Some(card) = self.cards.borrow().get(key) {
            card.name.set_text(name);
        }
    }

    /// Whether the card's menu offers the device's own settings (a
    /// connected device).
    pub fn set_settings_available(&self, key: &str, available: bool) {
        if let Some(card) = self.cards.borrow().get(key) {
            card.settings.set_sensitive(available);
        }
    }

    /// Whether the card's menu can start a trial now (the device refused
    /// live view, and no trial runs).
    pub fn set_trial_available(&self, key: &str, available: bool) {
        if let Some(card) = self.cards.borrow().get(key) {
            card.trial.set_sensitive(available);
        }
    }

    /// Shows the trial entry in every card's menu while the diagnostic log
    /// is on.
    pub fn set_trials_shown(&self, shown: bool) {
        self.trials_shown.set(shown);
        for card in self.cards.borrow().values() {
            card.trial.set_visible(shown);
        }
    }

    pub fn set_status(&self, key: &str, status: &Status) {
        if !matches!(status, Status::Connected | Status::Streaming) {
            self.clear_alarms(key, Source::Control);
        }
        self.statuses.borrow_mut().control.insert(key.to_string(), status.clone());
        self.render_status(key);
    }

    pub fn set_stream_status(&self, id: u64, key: &str, status: Option<Status>) {
        if !matches!(status, Some(Status::Connected | Status::Streaming)) {
            self.clear_alarms(key, Source::Tile(id));
        }
        let old = self.statuses.borrow_mut().streams.remove(&id);
        if let Some(status) = status {
            self.statuses.borrow_mut().streams.insert(id, (key.to_string(), status));
        }
        if let Some((old_key, _)) = old { if old_key != key {
            self.clear_alarms(&old_key, Source::Tile(id));
            self.render_status(&old_key);
        } }
        self.render_status(key);
    }

    fn render_status(&self, key: &str) {
        let status = self.statuses.borrow().displayed(key);
        let cards = self.cards.borrow();
        let Some(card) = cards.get(key) else { return };
        let (connected, text, tooltip) = match &status {
            Status::Streaming => (true, "Streaming", None),
            Status::Connecting => (false, "Connecting…", None),
            Status::Connected => (true, "Connected", None),
            Status::Failed(reason) => (false, "Not connected", Some(reason.as_str())),
            Status::LoginNeeded(reason) => (false, "Login required", Some(reason.as_str())),
        };
        if std::env::var("REOLING_DEBUG_UI").is_ok() {
            eprintln!("UI set_status {key}: {status:?}");
        }
        card.dot.remove_css_class("dim-label");
        card.dot.remove_css_class("status-connected");
        card.status.remove_css_class("dim-label");
        if connected {
            card.dot.add_css_class("status-connected");
        } else {
            card.dot.add_css_class("dim-label");
            card.status.add_css_class("dim-label");
        }
        card.status.set_text(text);
        card.status.set_tooltip_text(tooltip);
    }

    pub fn set_alarms(&self, key: &str, source: Source, updates: &[reoling::AlarmUpdate]) {
        let cards = self.cards.borrow();
        let Some(card) = cards.get(key) else { return };
        let now = Instant::now();
        self.alarms.borrow_mut().update(key, source, updates, now);
        self.render_alarms(key, card, now);
    }

    pub fn clear_alarms(&self, key: &str, source: Source) {
        self.alarms.borrow_mut().clear_source(key, source);
        if let Some(card) = self.cards.borrow().get(key) {
            self.render_alarms(key, card, Instant::now());
        }
    }

    fn render_alarms(&self, key: &str, card: &Card, now: Instant) {
        let alarms = self.alarms.borrow();
        // A hub's header also summarises alarms while its channels are folded.
        card.alarms.show(alarms.visible(key, None, now));
        for (channel, icons) in card.channel_alarms.borrow().iter() {
            icons.show(alarms.visible(key, Some(*channel), now));
        }
    }

    /// Lists the device's connected channels by name under its card. Without
    /// any, the card stays a plain single-camera card.
    pub fn set_channels(
        self: &Rc<Self>,
        key: &str,
        channels: &[reoling::ChannelInfo],
        current: u8,
    ) {
        let cards = self.cards.borrow();
        let Some(card) = cards.get(key) else { return };
        let online: Vec<&reoling::ChannelInfo> = channels.iter().filter(|c| c.online).collect();
        self.alarms.borrow_mut().retain_channels(key, channels);
        card.channel_alarms.borrow_mut().clear();
        while let Some(child) = card.channel_list.first_child() {
            card.channel_list.remove(&child);
        }
        let mut buttons = Vec::new();
        for channel in &online {
            let label = if channel.name.is_empty() {
                format!("Channel {}", u16::from(channel.channel_id) + 1)
            } else {
                channel.name.clone()
            };
            let button = ToggleButton::new();
            let text = Label::new(Some(&label));
            text.set_halign(gtk4::Align::Start);
            text.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            text.set_hexpand(true);
            let contents = GtkBox::new(Orientation::Horizontal, 6);
            let alarms = Icons::new();
            contents.append(&text);
            contents.append(&alarms.root);
            card.channel_alarms.borrow_mut().insert(channel.channel_id, alarms);
            button.set_child(Some(&contents));
            button.add_css_class("flat");
            button.set_active(channel.channel_id == current);
            let (id, k) = (channel.channel_id, key.to_string());
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(s) = weak.upgrade() {
                    (s.handlers.on_channel)(&k, id);
                }
            });
            super::multi_view::drag_source(&button, key, channel.channel_id, &text);
            card.channel_list.append(&button);
            buttons.push((channel.channel_id, button));
        }
        card.unfold.set_visible(!online.is_empty());
        card.current.set(current);
        show_channels(&buttons, card.unfold.is_active(), current);
        *card.channel_buttons.borrow_mut() = buttons;
        self.render_alarms(key, card, Instant::now());
    }

    /// Marks the channel being watched.
    pub fn mark_channel(&self, key: &str, channel: u8) {
        if let Some(card) = self.cards.borrow().get(key) {
            card.current.set(channel);
            let buttons = card.channel_buttons.borrow();
            for (id, button) in buttons.iter() {
                button.set_active(*id == channel);
            }
            show_channels(&buttons, card.unfold.is_active(), channel);
        }
    }
}
