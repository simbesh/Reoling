//! The Playback page: recorded footage of one device channel, a day at a
//! time. The device and channel come from the sidebar; a calendar picks the
//! day (recorded days are marked), the day timeline shows its recordings
//! and event windows and seeks, and the controls play, pause, jump between
//! events (under a detection filter applied here, not on the device) and
//! choose the speed and the stream.
//!
//! The page only says what it wants. The device's network thread does the
//! work and reports back as `PlaybackEvent`s, which are dropped here unless
//! they belong to the device on the page and to its current session (every
//! day, device or channel change starts a new one). Every time shown is
//! device-local, exactly as the device reports it: the host's zone is used
//! for nothing but the calendar's first month.
//!
//! A Download button saves a range of the day to an MP4 file
//! (`download_dialog` asks what, `download_job` does it on the device's
//! thread). The page shows the download's progress under the controls
//! and marks its range on the timeline; as everything else here, that
//! belongs to the session it started in, and the download runs on
//! whether or not the page still shows it.

use crate::ui::bridge::{
    DeviceLink, DownloadEvent, DownloadOutcome, DownloadRequest, FileSpan, PlaybackEvent, PlayerPhase, PlayerState,
};
use crate::ui::download_dialog::{self, Choice, Setup};
use crate::ui::playback_driver::{civil_at, civil_of, seconds_of_day, timeline_of};
use crate::ui::playback_timeline::{PlaybackTimeline, TimelineEvent};
use crate::ui::recording_file::size_text;
use crate::ui::video_view::VideoView;
use gtk4::prelude::*;
use gtk4::{
    Box as GtkBox, Button, Calendar, DropDown, Label, MenuButton, Orientation, Overlay, Popover, ProgressBar, Spinner,
    ToggleButton,
};
use reoling::{CivilTime, RecordStream, RecordedEvent, ReplaySpeed};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How often the cursor and the time label follow the picture.
const CURSOR_TICK: Duration = Duration::from_millis(250);

/// A month's recorded days are asked for again when it is shown more than
/// this long after they came (the device's current month gains days).
const MONTH_FRESH_FOR: Duration = Duration::from_secs(60);

/// How long a notice stays over the picture.
const NOTICE_FOR: Duration = Duration::from_secs(4);

/// After a seek the cursor stays where it was put until the device's thread
/// has taken the seek up, at most this long (an open over a relay can take
/// 20 s, and the close before it a few more).
const SEEK_HOLD: Duration = Duration::from_secs(30);

/// Less footage than this waiting in the picture: the day's last recording
/// has been played out.
const PLAYED_OUT_BELOW: Duration = Duration::from_millis(300);

/// The stream dropdown, in the live page's order and words (the download
/// dialog's too).
pub(crate) const STREAMS: [RecordStream; 2] = [RecordStream::Main, RecordStream::Sub];
pub(crate) const STREAM_LABELS: [&str; 2] = ["Main stream", "Sub stream"];

/// An event jump passes over a start this close to the position: the one
/// just played from (the device starts a little before the seek time), or
/// a second window at the same moment.
const EVENT_JUMP_SLACK: f64 = 2.0;

/// The detection filter: which event windows the timeline marks and the
/// event buttons jump between. Applied here; the device lists every kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventFilter {
    All,
    Motion,
    Person,
    Vehicle,
    Animal,
    Package,
    Zone,
}

impl EventFilter {
    /// In the dropdown's order.
    pub const ALL: [EventFilter; 7] = [
        EventFilter::All,
        EventFilter::Motion,
        EventFilter::Person,
        EventFilter::Vehicle,
        EventFilter::Animal,
        EventFilter::Package,
        EventFilter::Zone,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EventFilter::All => "All events",
            EventFilter::Motion => "Any motion",
            EventFilter::Person => "Person",
            EventFilter::Vehicle => "Vehicle",
            EventFilter::Animal => "Animal",
            EventFilter::Package => "Package",
            EventFilter::Zone => "Line crossing / zone",
        }
    }

    /// The kinds (as the device names them) the filter admits; `None`
    /// admits every kind. Each is one the event search asks the device for.
    pub fn kinds(self) -> Option<&'static [&'static str]> {
        match self {
            EventFilter::All => None,
            EventFilter::Motion => Some(&["md", "pir", "other"]),
            EventFilter::Person => Some(&["people", "face", "visitor"]),
            EventFilter::Vehicle => Some(&["vehicle", "nonmotorveh"]),
            EventFilter::Animal => Some(&["dog_cat"]),
            EventFilter::Package => Some(&["package"]),
            EventFilter::Zone => Some(&["crossline", "intrude", "loitering"]),
        }
    }

    /// Whether the filter shows an event of these kinds.
    pub fn admits(self, event: &RecordedEvent) -> bool {
        match self.kinds() {
            None => true,
            Some(kinds) => event.kinds.iter().any(|kind| kinds.contains(&kind.as_str())),
        }
    }
}

/// What the user reads for a kind as the device names it: every kind the
/// event search asks for has a name here (an unknown one is shown as the
/// device names it).
fn kind_label(kind: &str) -> &str {
    match kind {
        "md" => "Motion",
        "pir" => "PIR motion",
        "other" => "Other",
        "io" => "Alarm input",
        "people" => "Person",
        "face" => "Face",
        "vehicle" => "Vehicle",
        "nonmotorveh" => "Non-motor vehicle",
        "dog_cat" => "Animal",
        "visitor" => "Visitor",
        "cry" => "Crying",
        "package" => "Package",
        "crossline" => "Line crossing",
        "intrude" => "Intrusion",
        "loitering" => "Loitering",
        "legacy" => "Legacy alarm",
        "loss" => "Video loss",
        "answer" => "Doorbell answered",
        "tamper" => "Tampering",
        "lmsg" => "Message",
        other => other,
    }
}

/// Whether the page's device can be asked for recordings yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readiness {
    /// Not logged in (yet).
    Connecting,
    /// An NVR or Home Hub that has not sent its channel list on this
    /// connection: the requests need the cameras it names.
    Channels,
    Ready,
}

pub struct Handlers {
    /// Reconnect a lost device when the user selects recorded footage.
    pub reconnect: Box<dyn Fn(&str)>,
    /// Runs `f` with device `key`'s link, if it has one.
    pub with_link: Box<dyn Fn(&str, &dyn Fn(&DeviceLink))>,
    /// Device `key`'s name and the name of its camera on `channel`, for a
    /// download's file name.
    pub names: Box<dyn Fn(&str, u8) -> (String, String)>,
    /// Where downloads go (the recordings folder of the settings).
    pub download_dir: Box<dyn Fn() -> Option<PathBuf>>,
    /// The user chose another folder for downloads: kept in the settings.
    pub set_download_dir: Box<dyn Fn(String)>,
}

/// What the page needs to pick up where it was once a lost device is back.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Remembered {
    day: CivilTime,
    position: Option<CivilTime>,
    was_playing: bool,
}

/// A seek the device's thread has not taken up yet: the cursor stays on it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct PendingSeek {
    seconds: f64,
    at: CivilTime,
    since: Instant,
}

/// Looking for the latest recorded day: the month asked for, and whether it
/// is already the month before the first one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Choosing {
    year: u16,
    month: u8,
    second: bool,
}

/// The download started in the current session, as the page shows it.
#[derive(Debug, Clone, PartialEq)]
struct Download {
    name: String,
    /// The file, once saved.
    path: Option<PathBuf>,
    bytes: u64,
    estimate: Option<u64>,
    /// The range asked for (device-local), once the device accepted it.
    range: Option<(CivilTime, CivilTime)>,
    phase: DownloadPhase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DownloadPhase {
    /// Asked for; the device has not answered yet.
    Starting,
    Running,
    /// Cancel was pressed; the device has not stopped yet.
    Cancelling,
    Saved,
}

impl Download {
    fn new() -> Self {
        Download { name: String::new(), path: None, bytes: 0, estimate: None, range: None, phase: DownloadPhase::Starting }
    }

    /// Still reading from the device.
    fn running(&self) -> bool {
        self.phase != DownloadPhase::Saved
    }

    /// What the row under the controls says.
    fn text(&self) -> String {
        match self.phase {
            DownloadPhase::Starting => "Starting the download…".to_string(),
            DownloadPhase::Running => format!("Downloading {}", self.name),
            DownloadPhase::Cancelling => "Cancelling the download…".to_string(),
            DownloadPhase::Saved => format!("Saved {}", self.name),
        }
    }
}

/// What the bar shows at most while the download runs: the device's
/// estimate is only that (the devices deliver up to a third more than
/// it says), so the bar never fills before the file is saved.
const RUNNING_FRACTION_MAX: f64 = 0.99;

/// "1.2 MB of 3.4 MB · 35 %" and the fraction (at most
/// `RUNNING_FRACTION_MAX`: a download past the device's estimate reads
/// "99 %" until it is saved), or "1.2 MB" and none without an estimate
/// (the bar then pulses).
fn progress_of(bytes: u64, estimate: Option<u64>) -> (String, Option<f64>) {
    match estimate.filter(|&e| e > 0) {
        Some(estimate) => {
            let fraction = (bytes as f64 / estimate as f64).min(RUNNING_FRACTION_MAX);
            (format!("{} of {} · {:.0} %", size_text(bytes), size_text(estimate), fraction * 100.0), Some(fraction))
        }
        None => (size_text(bytes), None),
    }
}

#[derive(Clone, PartialEq)]
struct CardKey {
    at: CivilTime,
    file: FileSpan,
    kinds: Vec<String>,
    label: String,
}

struct EventCard {
    key: CardKey,
    at: CivilTime,
    requested: Cell<bool>,
    start: f64,
    end: f64,
    button: Button,
    picture: gtk4::DrawingArea,
    preview: Rc<RefCell<Option<gtk4::gdk_pixbuf::Pixbuf>>>,
    placeholder: Label,
}

pub struct PlaybackPage {
    scrubber: Rc<super::clip_scrubber::ClipScrubber>,
    carousel: gtk4::ScrolledWindow,
    cards_row: GtkBox,
    cards: RefCell<Vec<EventCard>>,
    thumbnail_revision: Cell<u64>,
    selected_card: Cell<Option<usize>>,
    thumbnails_pending: Cell<usize>,
    carousel_interaction: Rc<Cell<Option<Instant>>>,
    root: GtkBox,
    video: Rc<VideoView>,
    timeline: Rc<PlaybackTimeline>,
    message: Label,
    spinner: Spinner,
    notice: Label,
    notice_generation: Rc<Cell<u64>>,
    sidebar_toggle: ToggleButton,
    prev_day: Button,
    next_day: Button,
    date: MenuButton,
    popover: Popover,
    calendar: Calendar,
    play: Button,
    time: Label,
    whole_day: Button,
    speed: DropDown,
    stream: DropDown,
    prev_event: Button,
    next_event: Button,
    filter: DropDown,
    download_button: Button,
    download_row: GtkBox,
    download_label: Label,
    download_bar: ProgressBar,
    download_cancel: Button,
    download_open: Button,
    download_dismiss: Button,
    handlers: Handlers,

    /// The page is the visible one (set and cleared by `enter`/`leave` only).
    shown: Cell<bool>,
    /// The device key and channel on the page.
    device: RefCell<Option<(String, u8)>>,
    readiness: Cell<Readiness>,
    /// Why the device's connection went away, while it is away.
    lost: RefCell<Option<String>>,
    /// The current session; events of any other are stale.
    session: Cell<u64>,
    /// Midnight of the selected day (device-local).
    day: Cell<Option<CivilTime>>,
    /// The selected day's recordings: `None` while they are being listed.
    files: RefCell<Option<Result<Vec<FileSpan>, String>>>,
    /// The stream `files` were listed for.
    files_stream: Cell<RecordStream>,
    /// The selected day's event windows (every kind; the filter is applied
    /// when they are shown): `None` while they are being listed.
    events: RefCell<Option<Result<Vec<RecordedEvent>, String>>>,
    /// A failed event listing was reported in this session: the next ones
    /// (every day and stream lists anew) are not, the day plays all the same.
    events_failed: Cell<bool>,
    /// Recorded days per (device, channel, year, month), and when they came.
    months: RefCell<HashMap<(String, u8, u16, u8), (Vec<u8>, Instant)>>,
    /// Months asked for and not answered yet (device and channel on the page).
    asked: RefCell<HashSet<(u16, u8)>>,
    /// The month the calendar showed before its latest change.
    shown_month: Cell<Option<(u16, u8)>>,
    month_sync_pending: Cell<bool>,
    choosing: Cell<Option<Choosing>>,
    /// Why no day is selected, when that needs saying.
    day_note: RefCell<Option<String>>,
    /// The device thread's last word on the player (current session only).
    state: RefCell<Option<PlayerState>>,
    /// What the play button stands for: playing (it shows Pause) or not.
    playing: Cell<bool>,
    /// The playback generation of the page's last Play, Pause or seek (0:
    /// none in this session): a state from before it leaves `playing` as the
    /// user set it.
    command_gen: Cell<u64>,
    pending_seek: Cell<Option<PendingSeek>>,
    last_error: RefCell<Option<String>>,
    want_speed: Cell<ReplaySpeed>,
    want_stream: Cell<RecordStream>,
    /// The detection filter; it outlives sessions (it asks nothing of the
    /// device).
    want_filter: Cell<EventFilter>,
    /// Kept while the device is away.
    remembered: Cell<Option<Remembered>>,
    /// To be applied once the session's recordings are listed.
    restore: Cell<Option<Remembered>>,
    auto_latest: Cell<bool>,
    timer: RefCell<Option<glib::SourceId>>,
    /// Set while code, not the user, changes a control.
    updating: Cell<bool>,
    /// The download started in this session (see `on_download`).
    download: RefCell<Option<Download>>,
    /// The download dialog is open: the range it stands for shows on the
    /// timeline.
    dialog_open: Cell<bool>,
}

impl PlaybackPage {
    pub fn new(video: Rc<VideoView>, handlers: Handlers) -> Rc<Self> {
        // The picture, with the status message, the buffering spinner and
        // short notices over it (as on the live page).
        let message = Label::new(Some("Select a device"));
        message.add_css_class("title-2");
        message.add_css_class("dim-label");
        message.set_can_target(false);
        message.set_halign(gtk4::Align::Center);
        message.set_valign(gtk4::Align::Center);
        message.set_wrap(true);
        message.set_justify(gtk4::Justification::Center);
        let overlay = Overlay::new();
        overlay.set_hexpand(true);
        overlay.set_vexpand(true);
        let picture = video.widget();
        picture.set_hexpand(true);
        picture.set_vexpand(true);
        overlay.set_child(Some(picture));
        overlay.add_overlay(&message);
        let spinner = Spinner::new();
        spinner.set_size_request(48, 48);
        spinner.set_halign(gtk4::Align::Center);
        spinner.set_valign(gtk4::Align::Center);
        spinner.set_can_target(false);
        spinner.set_visible(false);
        overlay.add_overlay(&spinner);
        let notice = Label::new(None);
        notice.add_css_class("osd");
        notice.set_halign(gtk4::Align::Center);
        notice.set_valign(gtk4::Align::Start);
        notice.set_margin_top(12);
        notice.set_visible(false);
        notice.set_can_target(false);
        overlay.add_overlay(&notice);
        let scrubber = super::clip_scrubber::ClipScrubber::new();
        overlay.add_overlay(scrubber.widget());

        // The day's timeline.
        let timeline = PlaybackTimeline::new();
        let whole_day = Button::from_icon_name("zoom-fit-best-symbolic");
        whole_day.set_tooltip_text(Some("Whole day"));
        whole_day.set_valign(gtk4::Align::Center);
        let timeline_row = GtkBox::new(Orientation::Horizontal, 8);
        timeline_row.set_margin_top(6);
        timeline_row.set_margin_bottom(6);
        // The device list's divider takes presses up to about 15 px into the page.
        timeline_row.set_margin_start(16);
        timeline_row.set_margin_end(8);
        timeline_row.append(timeline.widget());
        timeline_row.append(&whole_day);

        // Day, play/pause and time, speed and stream.
        let sidebar_toggle = ToggleButton::new();
        sidebar_toggle.set_tooltip_text(Some("Show or hide the device list"));
        let prev_day = Button::from_icon_name("go-previous-symbolic");
        prev_day.set_tooltip_text(Some("Previous day"));
        let calendar = Calendar::new();
        let popover = Popover::new();
        popover.set_child(Some(&calendar));
        let date = MenuButton::new();
        date.set_label("Choose a day");
        date.set_always_show_arrow(true);
        date.set_tooltip_text(Some("Choose a day"));
        date.set_popover(Some(&popover));
        let next_day = Button::from_icon_name("go-next-symbolic");
        next_day.set_tooltip_text(Some("Next day"));
        let play = Button::from_icon_name("media-playback-start-symbolic");
        play.set_tooltip_text(Some("Play"));
        let time = Label::new(None);
        time.add_css_class("numeric");
        time.set_width_chars(19);
        time.set_xalign(0.0);
        let speed_labels: Vec<String> = ReplaySpeed::ALL.iter().map(|s| speed_label(*s)).collect();
        let speed_names: Vec<&str> = speed_labels.iter().map(String::as_str).collect();
        let speed = DropDown::from_strings(&speed_names);
        speed.set_selected(speed_index(ReplaySpeed::X1));
        speed.set_tooltip_text(Some("Speed"));
        let stream = DropDown::from_strings(&STREAM_LABELS);
        stream.set_selected(stream_index(RecordStream::Main));
        stream.set_tooltip_text(Some("Stream"));
        let prev_event = Button::from_icon_name("media-skip-backward-symbolic");
        prev_event.set_tooltip_text(Some("Previous event"));
        let next_event = Button::from_icon_name("media-skip-forward-symbolic");
        next_event.set_tooltip_text(Some("Next event"));
        let filter_labels: Vec<&str> = EventFilter::ALL.iter().map(|f| f.label()).collect();
        let filter = DropDown::from_strings(&filter_labels);
        filter.set_selected(filter_index(EventFilter::All));
        filter.set_tooltip_text(Some("Detection filter"));
        let download_button = Button::from_icon_name("document-save-symbolic");
        download_button.set_tooltip_text(Some("Download a recording"));
        let controls = GtkBox::new(Orientation::Horizontal, 8);
        controls.set_margin_top(6);
        controls.set_margin_bottom(6);
        controls.set_margin_start(8);
        controls.set_margin_end(8);
        controls.append(&sidebar_toggle);
        controls.append(&prev_day);
        controls.append(&date);
        controls.append(&next_day);
        controls.append(&gtk4::Separator::new(Orientation::Vertical));
        controls.append(&play);
        controls.append(&time);
        controls.append(&gtk4::Separator::new(Orientation::Vertical));
        controls.append(&prev_event);
        controls.append(&filter);
        controls.append(&next_event);
        let spacer = GtkBox::new(Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        controls.append(&spacer);
        controls.append(&speed);
        controls.append(&stream);
        controls.append(&download_button);

        // The download, under the controls while it runs and once it is
        // saved: what, how far, and Cancel; then Open folder.
        let download_label = Label::new(None);
        download_label.set_xalign(0.0);
        download_label.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        let download_bar = ProgressBar::new();
        download_bar.set_hexpand(true);
        download_bar.set_valign(gtk4::Align::Center);
        download_bar.set_show_text(true);
        let download_cancel = Button::with_label("Cancel");
        let download_open = Button::with_label("Open folder");
        let download_dismiss = Button::from_icon_name("window-close-symbolic");
        download_dismiss.set_tooltip_text(Some("Dismiss"));
        let download_row = GtkBox::new(Orientation::Horizontal, 8);
        download_row.set_margin_bottom(6);
        download_row.set_margin_start(8);
        download_row.set_margin_end(8);
        download_row.append(&download_label);
        download_row.append(&download_bar);
        download_row.append(&download_cancel);
        download_row.append(&download_open);
        download_row.append(&download_dismiss);
        download_row.set_visible(false);

        let css = gtk4::CssProvider::new();
        css.load_from_data(
            ".event-card { padding: 3px; border: 2px solid transparent; border-radius: 8px; background: @theme_bg_color; }
             .event-card.active-event { border-color: #3584e4; }");
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(&display, &css, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);
        }
        let cards_row = GtkBox::new(Orientation::Horizontal, 10);
        cards_row.set_margin_start(8);
        cards_row.set_margin_end(8);
        let carousel = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Automatic)
            .vscrollbar_policy(gtk4::PolicyType::Never)
            .min_content_height(164).max_content_height(164).vexpand(false).child(&cards_row).build();
        carousel.set_visible(true);
        let carousel_interaction = Rc::new(Cell::new(None));
        install_carousel_drag(&carousel, &carousel_interaction);
        let root = GtkBox::new(Orientation::Vertical, 0);
        root.append(&overlay);
        timeline_row.set_vexpand(false);
        controls.set_vexpand(false);
        download_row.set_vexpand(false);
        root.append(&carousel);
        root.append(&timeline_row);
        root.append(&controls);
        root.append(&download_row);

        let this = Rc::new(Self {
            scrubber,
            carousel, carousel_interaction, cards_row, cards: RefCell::new(Vec::new()),
            thumbnail_revision: Cell::new(0), selected_card: Cell::new(None), thumbnails_pending: Cell::new(0),
            root,
            video,
            timeline,
            message,
            spinner,
            notice,
            notice_generation: Rc::new(Cell::new(0)),
            sidebar_toggle,
            prev_day,
            next_day,
            date,
            popover,
            calendar,
            play,
            time,
            whole_day,
            speed,
            stream,
            prev_event,
            next_event,
            filter,
            download_button,
            download_row,
            download_label,
            download_bar,
            download_cancel,
            download_open,
            download_dismiss,
            handlers,
            shown: Cell::new(false),
            device: RefCell::new(None),
            readiness: Cell::new(Readiness::Connecting),
            lost: RefCell::new(None),
            session: Cell::new(0),
            day: Cell::new(None),
            files: RefCell::new(None),
            files_stream: Cell::new(RecordStream::Main),
            events: RefCell::new(None),
            events_failed: Cell::new(false),
            months: RefCell::new(HashMap::new()),
            asked: RefCell::new(HashSet::new()),
            shown_month: Cell::new(None),
            month_sync_pending: Cell::new(false),
            choosing: Cell::new(None),
            day_note: RefCell::new(None),
            state: RefCell::new(None),
            playing: Cell::new(false),
            command_gen: Cell::new(0),
            pending_seek: Cell::new(None),
            last_error: RefCell::new(None),
            want_speed: Cell::new(ReplaySpeed::X1),
            want_stream: Cell::new(RecordStream::Main),
            want_filter: Cell::new(EventFilter::All),
            remembered: Cell::new(None),
            restore: Cell::new(None),
            auto_latest: Cell::new(false),
            timer: RefCell::new(None),
            updating: Cell::new(false),
            download: RefCell::new(None),
            dialog_open: Cell::new(false),
        });
        this.wire();
        this.refresh();
        this
    }

    fn wire(self: &Rc<Self>) {
        let click = gtk4::GestureClick::new();
        click.set_button(1);
        click.set_name(Some("playback-video-toggle"));
        let weak = Rc::downgrade(self);
        // Attach to the picture, not its overlay: the scrub bar owns its
        // clicks. Zoom-panning claims the sequence and cancels this click.
        click.connect_released(move |_, presses, _, _| {
            if presses == 1 {
                if let Some(page) = weak.upgrade() { page.toggle_play(); }
            }
        });
        self.video.widget().add_controller(click);
        let weak = Rc::downgrade(self);
        self.scrubber.connect_seek(move |seconds| {
            if let Some(page) = weak.upgrade() { page.seek_to(seconds); }
        });
        let weak = Rc::downgrade(self);
        self.timeline.connect_seek_requested(move |seconds| {
            if let Some(p) = weak.upgrade() {
                p.seek_to(seconds);
            }
        });
        let weak = Rc::downgrade(self);
        self.whole_day.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                p.timeline.reset_view();
            }
        });
        let weak = Rc::downgrade(self);
        self.play.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                p.toggle_play();
            }
        });
        let weak = Rc::downgrade(self);
        self.prev_day.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                p.step_day(-1);
            }
        });
        let weak = Rc::downgrade(self);
        self.next_day.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                p.step_day(1);
            }
        });
        let weak = Rc::downgrade(self);
        self.speed.connect_selected_notify(move |dropdown| {
            if let Some(p) = weak.upgrade() {
                if !p.updating.get() {
                    let chosen = ReplaySpeed::ALL.get(dropdown.selected() as usize).copied();
                    if let Some(speed) = chosen {
                        p.speed_chosen(speed);
                    }
                }
            }
        });
        let weak = Rc::downgrade(self);
        self.stream.connect_selected_notify(move |dropdown| {
            if let Some(p) = weak.upgrade() {
                if !p.updating.get() {
                    if let Some(stream) = STREAMS.get(dropdown.selected() as usize).copied() {
                        p.stream_chosen(stream);
                    }
                }
            }
        });
        let weak = Rc::downgrade(self);
        self.filter.connect_selected_notify(move |dropdown| {
            if let Some(p) = weak.upgrade() {
                if !p.updating.get() {
                    if let Some(filter) = EventFilter::ALL.get(dropdown.selected() as usize).copied() {
                        p.filter_chosen(filter);
                    }
                }
            }
        });
        let weak = Rc::downgrade(self);
        self.prev_event.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                p.jump_event(false);
            }
        });
        let weak = Rc::downgrade(self);
        self.next_event.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                p.jump_event(true);
            }
        });
        let weak = Rc::downgrade(self);
        self.download_button.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                p.open_download_dialog();
            }
        });
        let weak = Rc::downgrade(self);
        self.download_cancel.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                p.cancel_download();
            }
        });
        let weak = Rc::downgrade(self);
        self.download_open.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                p.open_download_folder();
            }
        });
        let weak = Rc::downgrade(self);
        self.download_dismiss.connect_clicked(move |_| {
            if let Some(p) = weak.upgrade() {
                *p.download.borrow_mut() = None;
                p.refresh_selection();
                p.refresh();
            }
        });

        // A pick in the calendar. Whether a `day-selected` is a pick or part
        // of moving to another month is told by the month shown before:
        // `shown_month` only follows the calendar from an idle, after the
        // whole burst of signals, so the order GTK emits them in does not
        // matter.
        let weak = Rc::downgrade(self);
        self.calendar.connect_day_selected(move |calendar| {
            let Some(p) = weak.upgrade() else { return };
            if p.updating.get() {
                return;
            }
            let date = calendar.date();
            let Some(day) = day_of(date.year(), date.month(), date.day_of_month()) else { return };
            if p.shown_month.get() != Some((day.year, day.month)) {
                return; // moving to another month, not a pick
            }
            p.popover.popdown();
            p.open_day(day);
        });
        for property in ["month", "year"] {
            let weak = Rc::downgrade(self);
            self.calendar.connect_notify_local(Some(property), move |_, _| {
                if let Some(p) = weak.upgrade() {
                    p.calendar_moved_soon();
                }
            });
        }
        // Each time it opens, the calendar shows the selected day's month.
        let weak = Rc::downgrade(self);
        self.popover.connect_show(move |_| {
            if let Some(p) = weak.upgrade() {
                if let Some(day) = p.day.get() {
                    p.show_in_calendar(day);
                }
            }
        });
    }

    pub fn widget(&self) -> &GtkBox {
        &self.root
    }

    /// The page's own sidebar button; the window binds it to the live
    /// page's, so both show and hide the same sidebar.
    pub fn sidebar_toggle(&self) -> &ToggleButton {
        &self.sidebar_toggle
    }

    pub fn is_shown(&self) -> bool {
        self.shown.get()
    }

    pub fn device_key(&self) -> Option<String> {
        self.device.borrow().as_ref().map(|(key, _)| key.clone())
    }

    /// Whether footage of playback session `session` may be shown: the page
    /// is visible and that is its current session (sessions are numbered
    /// across devices, so this also tells the page's device from others).
    pub fn shows_session(&self, session: u64) -> bool {
        self.shown.get() && self.session.get() == session
    }

    /// The page became visible, with this device and channel (`None`: no
    /// device). It opens on the latest recorded day, at 1x, on the sub
    /// stream, paused.
    pub fn enter(self: &Rc<Self>, device: Option<(&str, u8)>, readiness: Readiness) {
        self.shown.set(true);
        self.want_speed.set(ReplaySpeed::X1);
        self.want_stream.set(RecordStream::Main);
        self.updating.set(true);
        self.speed.set_selected(speed_index(ReplaySpeed::X1));
        self.stream.set_selected(stream_index(RecordStream::Main));
        self.updating.set(false);
        *self.device.borrow_mut() = device.map(|(key, channel)| (key.to_string(), channel));
        self.readiness.set(readiness);
        *self.lost.borrow_mut() = None;
        self.remembered.set(None);
        self.forget_marks();
        self.clear_session();
        self.ensure_timer();
        if self.is_ready() {
            self.start_default();
        }
        self.refresh();
    }

    /// The page was hidden: ends the playback on the device, clears the
    /// picture and stops the cursor. `shown` goes first, so that the live
    /// view the window starts next is not held back by the page.
    pub fn leave(&self) {
        self.shown.set(false);
        self.send(|link| link.playback_close());
        self.stop_timer();
        self.remembered.set(None);
        self.clear_session();
        self.refresh();
    }

    /// A device or channel picked in the sidebar while the page is shown.
    /// The same one again changes nothing (or, while it is away, waits for
    /// it to come back). Another channel of the same device keeps the day.
    pub fn select(self: &Rc<Self>, key: &str, channel: u8, readiness: Readiness) {
        if !self.shown.get() {
            return;
        }
        let current = self.device.borrow().clone();
        let same_device = current.as_ref().is_some_and(|(k, _)| k == key);
        if same_device && current.as_ref().is_some_and(|(_, c)| *c == channel) {
            if !self.is_ready() {
                *self.lost.borrow_mut() = None;
                self.set_readiness(key, readiness);
            }
            return;
        }
        if !same_device {
            // One playback per device: the old one ends first.
            self.send(|link| link.playback_close());
        }
        let keep = if same_device { self.day.get() } else { None };
        *self.device.borrow_mut() = Some((key.to_string(), channel));
        self.readiness.set(readiness);
        *self.lost.borrow_mut() = None;
        self.remembered.set(None);
        self.forget_marks();
        self.clear_session();
        if let Some(day) = keep {
            // Shown at once, listed once the device is ready.
            self.day.set(Some(day));
            self.date.set_label(&date_text(day));
            self.timeline.set_day(Some((day.year, day.month, day.day)));
        }
        self.ensure_timer();
        if self.is_ready() {
            self.start();
        }
        self.refresh();
    }

    /// How far the page's device is (connected, channel list in). Starts
    /// the session once it becomes ready; nothing changes for a ready
    /// device telling it again (a device re-sends its channel list).
    pub fn set_readiness(self: &Rc<Self>, key: &str, readiness: Readiness) {
        if !self.shown.get() || self.device_key().as_deref() != Some(key) {
            return;
        }
        let was = self.readiness.replace(readiness);
        if readiness == Readiness::Ready && was != Readiness::Ready {
            *self.lost.borrow_mut() = None;
            self.ensure_timer();
            self.start();
        }
        self.refresh();
    }

    /// The page's device lost its connection: the picture stays frozen, the
    /// day and the position are kept for when it is back.
    pub fn device_lost(&self, key: &str, reason: &str) {
        if self.suspend(key) {
            *self.lost.borrow_mut() = Some(reason.to_string());
            self.refresh();
        }
    }

    /// The page's device is connecting again (a new login): as a loss, but
    /// the page only says it is connecting.
    pub fn device_reconnecting(&self, key: &str) {
        if self.suspend(key) {
            *self.lost.borrow_mut() = None;
            self.refresh();
        }
    }

    /// The page's device was removed.
    pub fn device_removed(&self, key: &str) {
        if self.device_key().as_deref() != Some(key) {
            return;
        }
        self.stop_timer();
        *self.device.borrow_mut() = None;
        *self.lost.borrow_mut() = None;
        self.remembered.set(None);
        self.forget_marks();
        self.months.borrow_mut().retain(|(k, ..), _| k != key);
        self.clear_session();
        self.refresh();
    }

    pub fn on_event(self: &Rc<Self>, key: &str, event: PlaybackEvent) {
        if !self.shown.get() || self.device_key().as_deref() != Some(key) {
            return;
        }
        match event {
            PlaybackEvent::Thumbnail { session, revision, at, jpeg } => {
                if session != self.session.get() || revision != self.thumbnail_revision.get() { return; }
                self.thumbnails_pending.set(self.thumbnails_pending.get().saturating_sub(1));
                for card in self.cards.borrow().iter().filter(|card| card.at == at) {
                    let preview = jpeg.as_ref().and_then(|bytes|
                        gtk4::gdk_pixbuf::Pixbuf::from_read(std::io::Cursor::new(bytes.clone())).ok());
                    if let Some(preview) = preview {
                        *card.preview.borrow_mut() = Some(preview);
                        card.picture.queue_draw();
                        card.placeholder.set_visible(false);
                    } else {
                        card.placeholder.set_text("Preview unavailable");
                    }
                }
            }
            PlaybackEvent::Month { channel, year, month, days } => self.month_answer(channel, year, month, days),
            PlaybackEvent::Day { session, stream, files, .. } => {
                if session == self.session.get() && stream == self.want_stream.get() {
                    self.day_answer(files);
                }
            }
            PlaybackEvent::Events { session, stream, events, .. } => {
                if session == self.session.get() && stream == self.want_stream.get() {
                    self.events_answer(events);
                }
            }
            PlaybackEvent::State(state) => {
                if state.session == self.session.get() {
                    self.state_changed(state);
                }
            }
            PlaybackEvent::Error { session, message } => {
                if session == self.session.get() {
                    self.pending_seek.set(None);
                    // What really plays after a refusal or a seek past the
                    // end (kept as it was once the stream broke off). A state
                    // from before the last Play, Pause or seek does not say;
                    // the state that follows the error does.
                    let phase = self.state.borrow().as_ref().filter(|s| self.is_current(s)).map(|s| s.phase);
                    if let Some(phase) = phase.filter(|&phase| phase != PlayerPhase::Failed) {
                        self.playing.set(plays(phase));
                    }
                    // On a day listed without recordings the message over the
                    // picture says so already.
                    if !matches!(&*self.files.borrow(), Some(Ok(files)) if files.is_empty()) {
                        self.notify(&message);
                    }
                    *self.last_error.borrow_mut() = Some(message);
                    self.refresh();
                }
            }
            PlaybackEvent::Notice { session, message } => {
                if session == self.session.get() {
                    self.notify(&message);
                }
            }
        }
    }

    // ---- sessions -----------------------------------------------------------

    fn is_ready(&self) -> bool {
        self.device.borrow().is_some() && self.readiness.get() == Readiness::Ready && self.lost.borrow().is_none()
    }

    /// Sends a command to the page's device.
    fn send(&self, f: impl Fn(&DeviceLink)) {
        let key = self.device_key();
        if let Some(key) = key {
            (self.handlers.with_link)(&key, &f);
        }
    }

    /// Sends a Play, Pause or seek (`f` returns the generation of the last
    /// one it sent) and notes it in `command_gen`.
    fn send_player(&self, f: impl Fn(&DeviceLink) -> u64) {
        let gen = Cell::new(None);
        self.send(|link| gen.set(Some(f(link))));
        if let Some(gen) = gen.get() {
            self.command_gen.set(gen);
        }
    }

    /// Whether `state` was sent after the device thread took up the page's
    /// last Play, Pause or seek.
    fn is_current(&self, state: &PlayerState) -> bool {
        state.gen >= self.command_gen.get()
    }

    /// Forgets the session: its events are stale from now on, the picture
    /// and the timeline are cleared.
    fn clear_session(&self) {
        self.scrubber.update(None, 0.0);
        self.send(|link| { let _ = link.thumbnails.send(None); });
        self.clear_cards();
        self.auto_latest.set(false);
        self.session.set(self.session.get() + 1);
        self.day.set(None);
        *self.files.borrow_mut() = None;
        *self.events.borrow_mut() = None;
        self.events_failed.set(false);
        *self.state.borrow_mut() = None;
        *self.last_error.borrow_mut() = None;
        *self.day_note.borrow_mut() = None;
        self.choosing.set(None);
        self.restore.set(None);
        self.pending_seek.set(None);
        self.playing.set(false);
        self.command_gen.set(0);
        // A download under way runs on; its progress belonged to the
        // session it started in.
        *self.download.borrow_mut() = None;
        self.video.reset();
        self.timeline.set_day(None);
        self.date.set_label("Choose a day");
        self.time.set_text("");
    }

    /// A ready device: back where it was if it was lost, else the selected
    /// day, else the latest recorded day.
    fn start(self: &Rc<Self>) {
        if let Some(remembered) = self.remembered.take() {
            if self.day.get() == Some(remembered.day) && self.has_files() {
                self.resume_session(remembered);
            } else {
                self.open_day(remembered.day);
                self.restore.set(Some(remembered));
            }
        } else if let Some(day) = self.day.get() {
            self.open_day(day);
        } else {
            self.start_default();
        }
    }

    /// A new connection needs its own recording IDs, but the visible day,
    /// timeline viewport, frozen video and cached previews remain valid.
    fn resume_session(self: &Rc<Self>, remembered: Remembered) {
        let Some((_, channel)) = self.device.borrow().clone() else { return };
        self.auto_latest.set(false);
        self.restore.set(Some(remembered));
        self.command_gen.set(0);
        *self.last_error.borrow_mut() = None;
        if let Some(at) = remembered.position {
            self.pending_seek.set(Some(PendingSeek {
                seconds: seconds_of_day(timeline_of(at), remembered.day), at, since: Instant::now(),
            }));
        }
        for card in self.cards.borrow().iter() {
            if card.preview.borrow().is_none() {
                card.requested.set(false);
                card.placeholder.set_text("Loading preview…");
            }
        }
        self.ensure_timer();
        self.send(|link| {
            link.playback_day(self.session.get(), channel, remembered.day, self.want_stream.get());
            if self.want_speed.get() != ReplaySpeed::X1 { link.playback_speed(self.want_speed.get()); }
        });
        self.refresh();
    }

    /// Looks for the latest recorded day, starting with the host's month
    /// (only a starting point: the days are the device's own).
    fn start_default(self: &Rc<Self>) {
        let Ok(now) = glib::DateTime::now_local() else { return };
        let Some(today) = day_of(now.year(), now.month(), now.day_of_month()) else { return };
        *self.day_note.borrow_mut() = None;
        self.choosing.set(Some(Choosing { year: today.year, month: today.month, second: false }));
        self.show_in_calendar(today);
        self.ensure_month(today.year, today.month);
        self.refresh();
    }

    /// Starts a session on `day`: lists its recordings, plays nothing.
    fn open_day(self: &Rc<Self>, day: CivilTime) {
        let day = CivilTime::start_of_day(day.year, day.month, day.day);
        let Some((_, channel)) = self.device.borrow().clone() else { return };
        self.clear_session();
        self.day.set(Some(day));
        self.date.set_label(&date_text(day));
        self.timeline.set_day(Some((day.year, day.month, day.day)));
        self.show_in_calendar(day);
        self.ensure_timer();
        self.refresh();
        if !self.is_ready() {
            return;
        }
        let (session, stream, speed) = (self.session.get(), self.want_stream.get(), self.want_speed.get());
        self.send(|link| {
            link.playback_day(session, channel, day, stream);
            // A device's player starts at 1x.
            if speed != ReplaySpeed::X1 {
                link.playback_speed(speed);
            }
        });
    }

    fn step_day(self: &Rc<Self>, delta: i64) {
        if let Some(day) = self.day.get() {
            self.open_day(day_after(day, delta));
        }
    }

    /// Marks the device as away; `false` if it is not the page's.
    fn suspend(&self, key: &str) -> bool {
        if !self.shown.get() || self.device_key().as_deref() != Some(key) {
            return false;
        }
        if self.remembered.get().is_none() {
            if let Some(day) = self.day.get() {
                let position = self.screen_position(day).map(|(_, at)| at);
                self.remembered.set(Some(Remembered { day, position, was_playing: self.playing.get() }));
            }
        }
        self.video.freeze();
        self.send(|link| { let _ = link.thumbnails.send(None); });
        self.thumbnails_pending.set(0);
        // A lost connection must not discard previews already received.
        for card in self.cards.borrow().iter() {
            if card.preview.borrow().is_none() {
                card.placeholder.set_text("Connection lost");
            }
        }
        self.stop_timer();
        self.readiness.set(Readiness::Connecting);
        // Nothing more comes from that connection; a new one starts anew.
        self.session.set(self.session.get() + 1);
        *self.state.borrow_mut() = None;
        self.pending_seek.set(None);
        self.choosing.set(None);
        self.restore.set(None);
        self.playing.set(false);
        self.command_gen.set(0);
        self.asked.borrow_mut().clear();
        // A download went with the connection (its partial file is
        // removed there); its row would wait for an end that never comes.
        if self.download_running() {
            self.notify("Download abandoned: connection lost");
        }
        *self.download.borrow_mut() = None;
        self.refresh_selection();
        true
    }

    // ---- the player -----------------------------------------------------------

    /// A click on the timeline (or an arrow key): plays from there. The
    /// cursor goes there at once.
    fn seek_to(&self, seconds: f64) {
        self.auto_latest.set(false);
        let Some(day) = self.day.get() else { return };
        // A day listed without recordings has nothing to play (the page says
        // so already); while it is still being listed, the seek goes out.
        let at = civil_at(day, seconds);
        if !self.is_ready() {
            let Some(key) = self.device_key() else { return };
            self.remembered.set(Some(Remembered { day, position: Some(at), was_playing: true }));
            self.timeline.set_position(Some(seconds));
            self.time.set_text(&time_text(at));
            *self.lost.borrow_mut() = None;
            self.refresh();
            (self.handlers.reconnect)(&key);
            return;
        }
        if matches!(&*self.files.borrow(), Some(Ok(files)) if files.is_empty()) { return; }
        if self.restore.get().is_some() {
            self.restore.set(Some(Remembered { day, position: Some(at), was_playing: true }));
        }
        self.pending_seek.set(Some(PendingSeek { seconds, at, since: Instant::now() }));
        self.timeline.set_position(Some(seconds));
        self.time.set_text(&time_text(at));
        self.playing.set(true);
        // Plays: a picture that failed is tried again (see `toggle_play`), unless the listed
        // files of this stream show the device thread will refuse the seek and open nothing.
        let refused = self.files_stream.get() == self.want_stream.get()
            && matches!(&*self.files.borrow(), Some(Ok(files)) if all_end_by(files, at));
        if !refused {
            self.video.retry_picture();
        }
        self.send_player(|link| link.playback_seek(at));
        self.refresh();
    }

    fn toggle_play(&self) {
        self.auto_latest.set(false);
        if !self.is_ready() || !self.has_files() {
            return;
        }
        if self.playing.get() {
            // At once, even if the device's thread is busy.
            self.video.freeze();
            self.playing.set(false);
            self.send_player(DeviceLink::playback_pause);
        } else {
            self.playing.set(true);
            // After "no picture" (see `picture_unavailable`), Play tries
            // again with a new sink; a picture that works keeps its sink.
            self.video.retry_picture();
            self.send_player(DeviceLink::playback_play);
        }
        self.refresh();
    }

    /// The footage cannot be shown here (see `VideoView::connect_problem`;
    /// the view keeps the reason, which the message over the picture shows):
    /// playback pauses as Pause would, so that the device stops sending what
    /// nothing can show. Play tries again.
    pub fn picture_unavailable(&self, _text: &str) {
        if self.playing.get() && self.is_ready() {
            self.video.freeze();
            self.playing.set(false);
            self.send_player(DeviceLink::playback_pause);
        }
        self.refresh();
    }

    fn speed_chosen(&self, speed: ReplaySpeed) {
        self.want_speed.set(speed);
        if self.is_ready() && self.day.get().is_some() {
            self.send(|link| link.playback_speed(speed));
        }
    }

    /// The other stream has other files: the day is listed again, and the
    /// timeline keeps the old ones until they come. Why the old stream showed
    /// no picture (see `picture_unavailable`) does not hold for the new one:
    /// that picture and its reason go first (`VideoView::retry_picture`), as
    /// the live view's do on a stream switch, and Play builds a sink for the
    /// new stream.
    fn stream_chosen(&self, stream: RecordStream) {
        self.auto_latest.set(false);
        self.send(|link| { let _ = link.thumbnails.send(None); });
        self.clear_cards();
        let failed = self.video.problem().is_some();
        if failed {
            self.video.retry_picture();
        }
        self.want_stream.set(stream);
        if self.is_ready() && self.day.get().is_some() {
            self.send(|link| link.playback_stream(stream));
        }
        if failed {
            self.refresh();
        }
    }

    fn day_answer(self: &Rc<Self>, files: Result<Vec<FileSpan>, String>) {
        let Some(day) = self.day.get() else { return };
        if let Err(error) = &files {
            if self.has_files() {
                self.notify(&format!("Could not refresh recordings: {error}"));
                self.restore.set(None);
                self.refresh();
                return;
            }
        }
        if let Ok(files) = &files {
            self.timeline.set_files(&spans_of(files, day));
        }
        let listed = files.as_ref().is_ok_and(|files| !files.is_empty());
        *self.files.borrow_mut() = Some(files);
        self.files_stream.set(self.want_stream.get());
        self.show_events();
        if let Some(back) = self.restore.take() {
            // Back after a lost connection: where it was, as it was.
            if let (Some(at), true) = (back.position, listed) {
                let seconds = seconds_of_day(timeline_of(at), day);
                self.pending_seek.set(Some(PendingSeek { seconds, at, since: Instant::now() }));
                self.playing.set(back.was_playing);
                self.send_player(|link| {
                    let gen = link.playback_seek(at);
                    if back.was_playing {
                        gen
                    } else {
                        link.playback_pause()
                    }
                });
            }
        }
        self.start_latest();
        self.refresh();
    }

    fn state_changed(&self, state: PlayerState) {
        // A state sent before the device thread saw the page's last Play,
        // Pause or seek says nothing about them: the button and the cursor
        // stay as the user left them.
        let current = self.is_current(&state);
        // The seek has been taken up once the player is anything but still
        // playing the footage from before it.
        if current && state.phase != PlayerPhase::Playing {
            self.pending_seek.set(None);
        }
        // A broken-off stream is followed by the lost connection: whether it
        // was playing is what the page remembers for when the device is back.
        if current && state.phase != PlayerPhase::Failed {
            self.playing.set(plays(state.phase));
        }
        *self.state.borrow_mut() = Some(state);
        self.refresh();
    }

    fn has_files(&self) -> bool {
        matches!(&*self.files.borrow(), Some(Ok(files)) if !files.is_empty())
    }

    // ---- events ---------------------------------------------------------------

    /// The day's event windows came (after its recordings): the bars show
    /// under the filter. The ones of the stream before stay until then. A
    /// failure is said once per session (the day plays without the bars).
    fn events_answer(&self, events: Result<Vec<RecordedEvent>, String>) {
        if let Err(e) = &events {
            if !self.events_failed.replace(true) {
                self.notify(&format!("Could not list the events: {e}"));
            }
            if matches!(&*self.events.borrow(), Some(Ok(_))) {
                self.refresh();
                return;
            }
        }
        *self.events.borrow_mut() = Some(events);
        self.show_events();
        self.start_latest();
        self.refresh();
    }

    /// Start once both answers arrive, unless the user has already sought,
    /// pressed Play/Pause, or chosen another day.
    fn start_latest(&self) {
        if !self.auto_latest.get() || !self.is_ready() { return; }
        let Some(day) = self.day.get() else { return };
        let target = {
            let files = self.files.borrow();
            let events = self.events.borrow();
            let (Some(files), Some(events)) = (files.as_ref(), events.as_ref()) else { return };
            files.as_ref().ok().and_then(|files| latest_start(files,
                events.as_ref().map(Vec::as_slice).unwrap_or(&[]), self.want_filter.get(), day))
        };
        self.auto_latest.set(false);
        if let Some((at, end)) = target {
            self.timeline.show_recent_hour(end);
            self.seek_to(at);
        }
    }

    /// The filter changed: the bars follow at once; the device is not asked.
    fn filter_chosen(&self, filter: EventFilter) {
        self.want_filter.set(filter);
        self.show_events();
        self.refresh();
    }

    /// The timeline marks the events the filter admits.
    fn show_events(&self) {
        let Some(day) = self.day.get() else { return };
        let shown = match &*self.events.borrow() {
            Some(Ok(events)) => timeline_events(events, self.want_filter.get(), day),
            _ => Vec::new(),
        };
        self.timeline.set_events(&shown);
        let files = self.files.borrow();
        let Some(Ok(files)) = files.as_ref() else { return };
        let keys: Vec<_> = shown.into_iter().filter_map(|event| {
            let at = civil_at(day, event.start);
            let file = *clip_for_event(files, at)?;
            Some(CardKey { at, file, kinds: event.kinds, label: event.label })
        }).collect();
        if self.cards.borrow().iter().map(|card| &card.key).eq(keys.iter()) { return; }
        let cached: Vec<_> = self.cards.borrow().iter().filter_map(|card|
            card.preview.borrow().clone().map(|preview| (card.at, preview))).collect();
        let scroll = self.carousel.hadjustment().value();
        self.clear_cards();
        let mut cards = self.cards.borrow_mut();
        for key in keys {
            let at = key.at;
            let file = &key.file;
            let start = seconds_of_day(timeline_of(file.start), day);
            let end = seconds_of_day(timeline_of(file.end), day);
            let picture = gtk4::DrawingArea::new();
            picture.set_content_width(200);
            picture.set_content_height(112);
            picture.set_vexpand(true);
            let preview: Rc<RefCell<Option<gtk4::gdk_pixbuf::Pixbuf>>> = Rc::new(RefCell::new(None));
            let pixels = Rc::clone(&preview);
            picture.set_draw_func(move |_, cr, width, height| {
                use gtk4::gdk::prelude::GdkCairoContextExt;
                if let Some(image) = pixels.borrow().as_ref() {
                    let scale = cover_scale(width as f64, height as f64, image.width() as f64, image.height() as f64);
                    cr.translate((width as f64 - image.width() as f64 * scale) / 2.0,
                        (height as f64 - image.height() as f64 * scale) / 2.0);
                    cr.scale(scale, scale);
                    cr.set_source_pixbuf(image, 0.0, 0.0);
                    let _ = cr.paint();
                }
            });
            let image = Overlay::new();
            image.set_vexpand(true);
            image.set_child(Some(&picture));
            let placeholder = Label::new(Some("Loading preview…"));
            placeholder.add_css_class("dim-label");
            image.add_overlay(&placeholder);
            let icon = gtk4::DrawingArea::new();
            let kinds = key.kinds.clone();
            icon.set_content_width(18 * kinds.len().max(1) as i32);
            icon.set_content_height(18);
            icon.set_halign(gtk4::Align::End);
            icon.set_valign(gtk4::Align::Start);
            icon.set_margin_top(3);
            icon.set_margin_end(3);
            icon.set_draw_func(move |_, cr, _, _| {
                cr.set_source_rgb(1.0, 1.0, 1.0);
                for kind in &kinds {
                    let _ = cr.save();
                    cr.translate(1.0, 1.0);
                    cr.scale(16.0 / 24.0, 16.0 / 24.0);
                    super::detections::draw_event(cr, kind);
                    let _ = cr.restore();
                    cr.translate(18.0, 0.0);
                }
            });
            image.add_overlay(&icon);
            let duration = Label::new(Some(&clip_duration(file)));
            duration.add_css_class("osd");
            duration.set_halign(gtk4::Align::Start);
            duration.set_valign(gtk4::Align::End);
            image.add_overlay(&duration);
            let content = GtkBox::new(Orientation::Vertical, 4);
            content.append(&image);
            let time = Label::new(Some(&format!("{:02}:{:02}:{:02}", file.start.hour, file.start.minute, file.start.second)));
            time.set_xalign(0.0);
            content.append(&time);
            let button = Button::new();
            button.set_child(Some(&content));
            button.add_css_class("event-card");
            button.set_tooltip_text(Some(&format!("{} at {} · Play clip from {}", key.label, time_text(at), time_text(file.start))));
            let timeline = Rc::clone(&self.timeline);
            button.connect_clicked(move |_| timeline.request_seek(start.max(0.0)));
            self.cards_row.append(&button);
            if let Some((_, loaded)) = cached.iter().find(|(time, _)| *time == at) {
                *preview.borrow_mut() = Some(loaded.clone());
                placeholder.set_visible(false);
            }
            let requested = Cell::new(preview.borrow().is_some());
            cards.push(EventCard { key, at, requested, start, end, button, picture, preview, placeholder });
        }
        self.carousel.set_visible(true);
        self.carousel.hadjustment().set_value(scroll);
    }

    fn clear_cards(&self) {
        self.send(|link| { let _ = link.thumbnails.send(None); });
        self.thumbnail_revision.set(self.thumbnail_revision.get() + 1);
        self.thumbnails_pending.set(0);
        self.selected_card.set(None);
        self.cards.borrow_mut().clear();
        while let Some(child) = self.cards_row.first_child() { self.cards_row.remove(&child); }
        self.carousel.set_visible(true);
    }

    // Re-evaluate visibility after each completed preview. Never queue offscreen
    // cards; the newest visible event gets the next request.
    fn load_visible_thumbnails(&self, day: CivilTime) {
        if self.thumbnails_pending.get() != 0 || !self.is_ready() || !self.carousel.is_mapped() { return; }
        let adj = self.carousel.hadjustment();
        if adj.page_size() <= 0.0 { return; }
        let times: Vec<_> = self.cards.borrow().iter().rev().filter(|card| {
            let rect = card.button.allocation();
            !card.requested.get() && visible_card(f64::from(rect.x()), f64::from(rect.width()),
                adj.value(), adj.page_size())
        }).take(1).map(|card| { card.requested.set(true); card.at }).collect();
        if times.is_empty() { return; }
        self.thumbnails_pending.set(times.len());
        if let Some((_, channel)) = self.device.borrow().as_ref() {
            let request = super::event_thumbnails::Request {
                session: self.session.get(), revision: self.thumbnail_revision.get(), channel: *channel, day, times,
            };
            self.send(|link| { let _ = link.thumbnails.send(Some(request.clone())); });
        }
    }

    /// Whether the filter admits any of the day's events.
    fn has_matching_events(&self) -> bool {
        let filter = self.want_filter.get();
        matches!(&*self.events.borrow(), Some(Ok(events)) if events.iter().any(|e| filter.admits(e)))
    }

    /// The previous or next event button: plays from the start of the
    /// nearest event the filter admits before or after the position on
    /// screen (with none, the day's last or first).
    fn jump_event(&self, forward: bool) {
        let Some(day) = self.day.get() else { return };
        let starts = match &*self.events.borrow() {
            Some(Ok(events)) => event_starts(events, self.want_filter.get(), day),
            _ => Vec::new(),
        };
        let position = self.screen_position(day).map(|(seconds, _)| seconds);
        let target =
            if forward { next_event_start(&starts, position) } else { previous_event_start(&starts, position) };
        match target {
            Some(at) => self.seek_to(at),
            None => self.notify(if forward { "No later event" } else { "No earlier event" }),
        }
    }

    // ---- calendar -------------------------------------------------------------

    /// Selects `day` in the calendar (no pick) and shows its month.
    fn show_in_calendar(self: &Rc<Self>, day: CivilTime) {
        if let Ok(date) = glib::DateTime::from_local(i32::from(day.year), i32::from(day.month), i32::from(day.day), 12, 0, 0.0) {
            self.updating.set(true);
            self.calendar.select_day(&date);
            self.updating.set(false);
        }
        if self.shown_month.get() != Some((day.year, day.month)) {
            self.month_shown(day.year, day.month);
        }
    }

    /// The calendar moved to another month or year: follow it once the
    /// signals of that move are all out.
    fn calendar_moved_soon(self: &Rc<Self>) {
        if self.month_sync_pending.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(p) = weak.upgrade() {
                p.month_sync_pending.set(false);
                let year = p.calendar.property::<i32>("year");
                let month = p.calendar.property::<i32>("month") + 1;
                if let (Ok(year), Ok(month)) = (u16::try_from(year), u8::try_from(month)) {
                    if p.shown_month.get() != Some((year, month)) {
                        p.month_shown(year, month);
                    }
                }
            }
        });
    }

    /// The calendar shows `year`/`month`: its marks are the known recorded
    /// days, asked for when not known or no longer fresh.
    fn month_shown(self: &Rc<Self>, year: u16, month: u8) {
        self.shown_month.set(Some((year, month)));
        let known = self.cached_month(year, month).map(|(days, _)| days);
        self.mark_days(known.as_deref().unwrap_or(&[]));
        self.ensure_month(year, month);
    }

    fn mark_days(&self, days: &[u8]) {
        self.calendar.clear_marks();
        for day in days {
            self.calendar.mark_day(u32::from(*day));
        }
    }

    /// Another device, channel or connection: the marks are marked again
    /// (and asked for) the next time a month is shown, whichever it is.
    fn forget_marks(&self) {
        self.asked.borrow_mut().clear();
        self.shown_month.set(None);
        self.calendar.clear_marks();
    }

    fn cached_month(&self, year: u16, month: u8) -> Option<(Vec<u8>, Instant)> {
        let (key, channel) = self.device.borrow().clone()?;
        self.months.borrow().get(&(key, channel, year, month)).cloned()
    }

    /// Uses the month's days if they are fresh, else asks for them.
    fn ensure_month(self: &Rc<Self>, year: u16, month: u8) {
        if !self.is_ready() {
            return;
        }
        let Some((_, channel)) = self.device.borrow().clone() else { return };
        match self.cached_month(year, month) {
            Some((days, fetched)) if is_fresh(fetched, Instant::now()) => self.month_known(year, month, &days),
            _ => {
                if self.asked.borrow_mut().insert((year, month)) {
                    self.send(|link| link.playback_month(channel, year, month));
                }
            }
        }
    }

    fn month_answer(self: &Rc<Self>, channel: u8, year: u16, month: u8, days: Result<Vec<u8>, String>) {
        let Some((key, current)) = self.device.borrow().clone() else { return };
        if channel != current {
            return;
        }
        self.asked.borrow_mut().remove(&(year, month));
        match days {
            Ok(days) => {
                self.months.borrow_mut().insert((key, channel, year, month), (days.clone(), Instant::now()));
                self.month_known(year, month, &days);
            }
            Err(e) => {
                let text = format!("Could not list the recordings: {e}");
                if self.choosing.get().is_some_and(|c| (c.year, c.month) == (year, month)) {
                    self.choosing.set(None);
                    *self.day_note.borrow_mut() = Some(text);
                    self.refresh();
                } else {
                    self.notify(&text);
                }
            }
        }
    }

    /// A month's recorded days are known: marked if shown, and the latest
    /// one picked while looking for the default day.
    fn month_known(self: &Rc<Self>, year: u16, month: u8, days: &[u8]) {
        if self.shown_month.get() == Some((year, month)) {
            self.mark_days(days);
        }
        let Some(choosing) = self.choosing.get().filter(|c| (c.year, c.month) == (year, month)) else { return };
        if let Some(day) = latest_day(year, month, days) {
            self.open_day(day);
            self.auto_latest.set(true);
        } else if !choosing.second {
            let (year, month) = previous_month(year, month);
            self.choosing.set(Some(Choosing { year, month, second: true }));
            self.ensure_month(year, month);
        } else {
            self.choosing.set(None);
            *self.day_note.borrow_mut() = Some("No recordings in the last two months".to_string());
            self.refresh();
        }
    }

    // ---- what is on screen ----------------------------------------------------

    fn ensure_timer(self: &Rc<Self>) {
        if self.timer.borrow().is_some() {
            return;
        }
        let weak = Rc::downgrade(self);
        // Never stops by itself: `stop_timer` is the only way it ends.
        let id = glib::timeout_add_local(CURSOR_TICK, move || {
            if let Some(p) = weak.upgrade() {
                p.tick();
            }
            glib::ControlFlow::Continue
        });
        *self.timer.borrow_mut() = Some(id);
    }

    fn stop_timer(&self) {
        if let Some(id) = self.timer.borrow_mut().take() {
            id.remove();
        }
    }

    /// The cursor and the time label follow the picture.
    fn tick(&self) {
        self.pulse_download();
        let Some(day) = self.day.get() else { return };
        let position = self.screen_position(day);
        self.timeline.set_position(position.map(|(seconds, _)| seconds));
        let cards = self.cards.borrow();
        let selected = position.and_then(|(seconds, _)| cards.iter().enumerate()
            .filter(|(_, card)| seconds >= card.start && seconds < card.end)
            .min_by(|(_, a), (_, b)| {
                let distance = |card: &EventCard| (seconds_of_day(timeline_of(card.at), day) - seconds).abs();
                distance(a).total_cmp(&distance(b))
            }).map(|(index, _)| index));
        if self.selected_card.replace(selected) != selected {
            for (index, card) in cards.iter().enumerate() {
                if Some(index) == selected {
                    card.button.add_css_class("active-event");
                    let adj = self.carousel.hadjustment();
                    let allocation = card.button.allocation();
                    let x = f64::from(allocation.x());
                    let right = x + f64::from(allocation.width());
                    let follow = self.carousel_interaction.get().map_or(true, |at| at.elapsed() >= Duration::from_secs(5));
                    if follow && (x < adj.value() || right > adj.value() + adj.page_size()) {
                        adj.set_value((x - (adj.page_size() - f64::from(allocation.width())) / 2.0)
                            .clamp(adj.lower(), (adj.upper() - adj.page_size()).max(adj.lower())));
                    }
                } else { card.button.remove_css_class("active-event"); }
            }
        }
        drop(cards);
        self.load_visible_thumbnails(day);
        let text = position.map(|(_, at)| time_text(at)).unwrap_or_default();
        if self.time.text() != text {
            self.time.set_text(&text);
        }
        self.refresh();
    }

    fn refresh_scrubber(&self) {
        let Some(day) = self.day.get() else { self.scrubber.update(None, 0.0); return };
        let position = self.screen_position(day).map(|(seconds, _)| seconds);
        let files = self.files.borrow();
        let clip = files.as_ref().and_then(|result| result.as_ref().ok()).and_then(|files| {
            let at = position.map(|seconds| civil_at(day, seconds));
            let file = at.and_then(|at| clip_for_event(files, at)).or_else(|| {
                self.state.borrow().as_ref().and_then(|state| state.file).and_then(|i| files.get(i))
            })?;
            Some(super::clip_scrubber::ClipRange {
                start: seconds_of_day(timeline_of(file.start), day).max(0.0),
                end: seconds_of_day(timeline_of(file.end), day).min(86400.0),
            })
        });
        self.scrubber.update(clip, position.unwrap_or(0.0));
    }

    /// Where the picture is (seconds of `day`, and the device-local time):
    /// a seek not taken up yet, else the footage on screen, else the
    /// player's last target.
    fn screen_position(&self, day: CivilTime) -> Option<(f64, CivilTime)> {
        if let Some(at) = self.restore.get().and_then(|back| back.position) {
            return Some((seconds_of_day(timeline_of(at), day), at));
        }
        if let Some(seek) = self.pending_seek.get() {
            if seek.since.elapsed() < SEEK_HOLD {
                return Some((seek.seconds, seek.at));
            }
            self.pending_seek.set(None);
        }
        let shown = self
            .video
            .current_sink()
            .and_then(|sink| sink.replay_status())
            .map(|status| status.position)
            .filter(|position| !position.is_zero());
        if let Some(position) = shown {
            return Some((seconds_of_day(position, day), civil_of(position)));
        }
        let at = self.state.borrow().as_ref().and_then(|state| state.at)?;
        Some((seconds_of_day(timeline_of(at), day), at))
    }

    /// Whether the picture has played out what it held.
    fn played_out(&self) -> bool {
        self.video
            .current_sink()
            .and_then(|sink| sink.replay_status())
            .map_or(true, |status| status.buffered < PLAYED_OUT_BELOW)
    }

    /// Brings the controls, the spinner and the message in line with the
    /// page's state.
    fn refresh(&self) {
        self.refresh_scrubber();
        let ready = self.is_ready();
        let has_day = self.day.get().is_some();
        let has_files = self.has_files();
        self.prev_day.set_sensitive(ready && has_day);
        self.next_day.set_sensitive(ready && has_day);
        self.date.set_sensitive(ready);
        self.timeline.widget().set_sensitive(ready && has_day);
        self.whole_day.set_sensitive(has_day);
        self.play.set_sensitive(ready && has_files);
        self.speed.set_sensitive(ready);
        self.stream.set_sensitive(ready);
        self.filter.set_sensitive(ready);
        let can_jump = ready && has_files && self.has_matching_events();
        self.prev_event.set_sensitive(can_jump);
        self.next_event.set_sensitive(can_jump);
        let (icon, tip) = if self.playing.get() {
            ("media-playback-pause-symbolic", "Pause")
        } else {
            ("media-playback-start-symbolic", "Play")
        };
        if self.play.icon_name().as_deref() != Some(icon) {
            self.play.set_icon_name(icon);
            self.play.set_tooltip_text(Some(tip));
        }
        self.refresh_download_row(ready && has_files);
        let state = self.state.borrow().clone();
        // Not once the user has paused: a state from before the pause may
        // still say buffering.
        let buffering = ready && self.playing.get() && state.as_ref().is_some_and(|s| s.buffering);
        if self.spinner.is_visible() != buffering {
            self.spinner.set_visible(buffering);
            self.spinner.set_spinning(buffering);
        }
        let files = self.files.borrow();
        let day_note = self.day_note.borrow();
        let lost = self.lost.borrow();
        let last_error = self.last_error.borrow();
        let phase = state.as_ref().map(|s| s.phase);
        let problem = self.video.problem();
        let situation = Situation {
            device: self.device.borrow().is_some(),
            lost: lost.as_deref(),
            readiness: self.readiness.get(),
            choosing: self.choosing.get().is_some(),
            day_note: day_note.as_deref(),
            day: has_day,
            files: files.as_ref().map(|f| f.as_ref().map(Vec::len).map_err(String::as_str)),
            phase,
            picture: self.video.current_sink().is_some(),
            played_out: phase == Some(PlayerPhase::Ended) && self.played_out(),
            error: last_error.as_deref(),
            problem: problem.as_deref(),
        };
        match message_of(&situation) {
            Some(text) => {
                if self.message.text() != text {
                    self.message.set_text(&text);
                }
                self.message.set_visible(true);
            }
            None => self.message.set_visible(false),
        }
    }

    // ---- downloads ------------------------------------------------------------

    fn download_running(&self) -> bool {
        self.download.borrow().as_ref().is_some_and(Download::running)
    }

    /// The Download button: the dialog, offered the position on screen
    /// (else the day's first recording), the current stream and the
    /// settings' folder.
    fn open_download_dialog(self: &Rc<Self>) {
        let Some(day) = self.day.get() else { return };
        if !self.is_ready() || !self.has_files() || self.download_running() || self.dialog_open.get() {
            return;
        }
        let Some((key, channel)) = self.device.borrow().clone() else { return };
        let Some(dir) = (self.handlers.download_dir)() else {
            self.notify("Could not create the download folder");
            return;
        };
        let (device, camera) = (self.handlers.names)(&key, channel);
        let listed = match &*self.files.borrow() {
            Some(Ok(files)) => Some((self.files_stream.get(), files.clone())),
            _ => None,
        };
        let first = listed.as_ref().and_then(|(_, files)| files.first()).map(|f| f.start);
        // A time of the day: a position in a file from the evening before
        // (or running into the next day) is brought back into it.
        let start = self.screen_position(day).map(|(_, at)| at).or(first).unwrap_or(day);
        let start = start.clamp(day, day.add_seconds(86_399));
        let setup = Setup { day, start, stream: self.want_stream.get(), listed, dir, device, camera };
        let parent = self.root.root().and_then(|root| root.downcast::<gtk4::Window>().ok());
        self.dialog_open.set(true);
        let (w1, w2, w3, w4) = (Rc::downgrade(self), Rc::downgrade(self), Rc::downgrade(self), Rc::downgrade(self));
        download_dialog::open(
            parent.as_ref(),
            setup,
            move |range| {
                if let Some(p) = w1.upgrade() {
                    p.show_selection(range);
                }
            },
            move |dir| {
                if let Some(p) = w2.upgrade() {
                    (p.handlers.set_download_dir)(dir);
                }
            },
            move |choice| {
                if let Some(p) = w3.upgrade() {
                    p.start_download(choice);
                }
            },
            move || {
                if let Some(p) = w4.upgrade() {
                    p.dialog_open.set(false);
                    p.refresh_selection();
                }
            },
        );
    }

    /// The dialog's choice: the playback is paused (a download needs the
    /// device's connection to itself; Play carries on afterwards) and the
    /// device's thread asked.
    fn start_download(&self, choice: Choice) {
        let Some(day) = self.day.get() else { return };
        let Some((key, channel)) = self.device.borrow().clone() else { return };
        if !self.is_ready() || self.download_running() {
            return;
        }
        if self.playing.get() {
            self.video.freeze();
            self.playing.set(false);
            self.send_player(DeviceLink::playback_pause);
            self.notify("Playback paused for the download");
        }
        let (device, camera) = (self.handlers.names)(&key, channel);
        let request = DownloadRequest {
            session: self.session.get(),
            channel,
            day,
            start: choice.start,
            duration: choice.duration,
            stream: choice.stream,
            dir: choice.dir,
            device,
            camera,
        };
        *self.download.borrow_mut() = Some(Download::new());
        self.send(|link| link.download(request.clone()));
        self.refresh();
    }

    /// What the device's thread says about a download: dropped unless it
    /// is the page's device's and of the current session (a day or
    /// device left meanwhile keeps its download to itself).
    pub fn on_download(&self, key: &str, event: DownloadEvent) {
        if !self.shown.get() || self.device_key().as_deref() != Some(key) || event.session() != self.session.get() {
            return;
        }
        match event {
            DownloadEvent::Started { name, estimate, start, end, .. } => {
                if let Some(d) = self.download.borrow_mut().as_mut() {
                    d.name = name;
                    d.estimate = estimate;
                    d.range = Some((start, end));
                    if d.phase == DownloadPhase::Starting {
                        d.phase = DownloadPhase::Running;
                    }
                }
            }
            DownloadEvent::Progress { bytes, estimate, .. } => {
                if let Some(d) = self.download.borrow_mut().as_mut() {
                    d.bytes = bytes;
                    d.estimate = estimate;
                }
            }
            DownloadEvent::Finished { outcome, .. } => match outcome {
                DownloadOutcome::Saved { name, path, bytes } => {
                    {
                        let mut download = self.download.borrow_mut();
                        let d = download.get_or_insert_with(Download::new);
                        d.name = name.clone();
                        d.path = Some(path);
                        d.bytes = bytes;
                        d.estimate = Some(bytes);
                        d.phase = DownloadPhase::Saved;
                    }
                    self.notify(&format!("Saved {name}"));
                }
                DownloadOutcome::Cancelled => {
                    *self.download.borrow_mut() = None;
                    self.notify("Download cancelled");
                }
                DownloadOutcome::Failed(message) => {
                    *self.download.borrow_mut() = None;
                    self.notify(&message);
                }
            },
        }
        self.refresh_selection();
        self.refresh();
    }

    /// The Cancel button: the device is asked to stop; the partial file
    /// goes.
    fn cancel_download(&self) {
        {
            let mut download = self.download.borrow_mut();
            match download.as_mut() {
                Some(d) if matches!(d.phase, DownloadPhase::Starting | DownloadPhase::Running) => {
                    d.phase = DownloadPhase::Cancelling;
                }
                _ => return,
            }
        }
        self.send(|link| link.download_cancel());
        self.refresh();
    }

    /// The saved file's folder, in the file manager.
    fn open_download_folder(&self) {
        let dir = self
            .download
            .borrow()
            .as_ref()
            .and_then(|d| d.path.as_ref())
            .and_then(|path| path.parent().map(Path::to_path_buf));
        if let Some(uri) = dir.and_then(|dir| glib::filename_to_uri(&dir, None).ok()) {
            crate::ui::dialogs::open_uri(&uri);
        }
    }

    /// The timeline marks `range` (device-local) as the download's.
    fn show_selection(&self, range: Option<(CivilTime, CivilTime)>) {
        let Some(day) = self.day.get() else { return };
        self.timeline.set_selection(
            range.map(|(start, end)| (seconds_of_day(timeline_of(start), day), seconds_of_day(timeline_of(end), day))),
        );
    }

    /// The running download's range, or none (while the dialog is open,
    /// its own range shows instead).
    fn refresh_selection(&self) {
        if self.dialog_open.get() {
            return;
        }
        let range = self.download.borrow().as_ref().filter(|d| d.running()).and_then(|d| d.range);
        self.show_selection(range);
    }

    /// The row under the controls, and the Download button (`usable`: the
    /// day's recordings are listed on a ready device).
    fn refresh_download_row(&self, usable: bool) {
        let download = self.download.borrow();
        let running = download.as_ref().is_some_and(Download::running);
        self.download_button.set_sensitive(usable && !running);
        let Some(d) = download.as_ref() else {
            self.download_row.set_visible(false);
            return;
        };
        let text = d.text();
        if self.download_label.text() != text {
            self.download_label.set_text(&text);
        }
        if running {
            let (bar_text, fraction) = progress_of(d.bytes, d.estimate);
            if self.download_bar.text().as_deref() != Some(bar_text.as_str()) {
                self.download_bar.set_text(Some(&bar_text));
            }
            if let Some(fraction) = fraction {
                self.download_bar.set_fraction(fraction);
            }
        }
        self.download_bar.set_visible(running);
        self.download_cancel.set_visible(running);
        self.download_cancel.set_sensitive(matches!(d.phase, DownloadPhase::Starting | DownloadPhase::Running));
        self.download_open.set_visible(d.phase == DownloadPhase::Saved);
        self.download_dismiss.set_visible(!running);
        self.download_row.set_visible(true);
    }

    /// Without an estimate the bar shows activity instead of a fraction.
    fn pulse_download(&self) {
        let indeterminate =
            self.download.borrow().as_ref().is_some_and(|d| d.running() && d.estimate.filter(|&e| e > 0).is_none());
        if indeterminate {
            self.download_bar.pulse();
        }
    }

    /// A short message over the picture, for a few seconds (a newer one
    /// takes its place).
    fn notify(&self, text: &str) {
        self.notice.set_text(text);
        self.notice.set_visible(true);
        let generation = self.notice_generation.get() + 1;
        self.notice_generation.set(generation);
        let (notice, current) = (self.notice.downgrade(), Rc::clone(&self.notice_generation));
        glib::timeout_add_local_once(NOTICE_FOR, move || {
            if let Some(notice) = notice.upgrade() {
                if current.get() == generation {
                    notice.set_visible(false);
                }
            }
        });
    }
}

/// Plays or is about to: what the play button shows as Pause.
fn plays(phase: PlayerPhase) -> bool {
    matches!(phase, PlayerPhase::Opening | PlayerPhase::Playing)
}

/// What the page knows, for the message over the picture.
struct Situation<'a> {
    device: bool,
    lost: Option<&'a str>,
    readiness: Readiness,
    /// Looking for the latest recorded day.
    choosing: bool,
    day_note: Option<&'a str>,
    day: bool,
    /// The day's recordings: `None` while listed, else how many or why not.
    files: Option<Result<usize, &'a str>>,
    phase: Option<PlayerPhase>,
    /// Footage has reached the picture in this session.
    picture: bool,
    /// After the day's last recording, the picture has played out.
    played_out: bool,
    error: Option<&'a str>,
    /// Why the footage cannot be shown (see `VideoView::problem`).
    problem: Option<&'a str>,
}

/// The message over the picture, or none when the picture speaks for
/// itself.
fn message_of(s: &Situation) -> Option<String> {
    if !s.device {
        return Some("Select a device".to_string());
    }
    if let Some(reason) = s.lost {
        return Some(format!("Disconnected: {reason}"));
    }
    match s.readiness {
        Readiness::Connecting => return Some("Connecting…".to_string()),
        Readiness::Channels => return Some("Waiting for the channel list…".to_string()),
        Readiness::Ready => {}
    }
    if !s.day {
        return Some(match (s.choosing, s.day_note) {
            (false, Some(note)) => note.to_string(),
            (false, None) => "Choose a day".to_string(),
            (true, _) => "Searching…".to_string(),
        });
    }
    match s.files {
        None => return Some("Searching…".to_string()),
        Some(Err(e)) => return Some(format!("Could not list the recordings: {e}")),
        Some(Ok(0)) => return Some("No recordings on this day".to_string()),
        Some(Ok(_)) => {}
    }
    if let Some(problem) = s.problem {
        return Some(problem.to_string());
    }
    match s.phase {
        None | Some(PlayerPhase::Idle) => Some("Click the timeline or press Play".to_string()),
        Some(PlayerPhase::Paused) if !s.picture => Some("Click the timeline or press Play".to_string()),
        Some(PlayerPhase::Ended) if s.played_out => Some("End of the day's recordings".to_string()),
        Some(PlayerPhase::Failed) => Some(s.error.unwrap_or("The recording broke off").to_string()),
        _ => None,
    }
}

/// The day `year`-`month`-`day` (as GLib numbers them), if there is one.
fn day_of(year: i32, month: i32, day: i32) -> Option<CivilTime> {
    let day = CivilTime::start_of_day(u16::try_from(year).ok()?, u8::try_from(month).ok()?, u8::try_from(day).ok()?);
    day.is_valid().then_some(day)
}

/// The latest of a month's recorded days.
fn latest_day(year: u16, month: u8, days: &[u8]) -> Option<CivilTime> {
    days.iter()
        .copied()
        .filter_map(|day| day_of(i32::from(year), i32::from(month), i32::from(day)))
        .max()
}

/// Midnight of the day `delta` days after `day`'s.
fn day_after(day: CivilTime, delta: i64) -> CivilTime {
    CivilTime::start_of_day(day.year, day.month, day.day).add_seconds(delta * 86_400)
}

fn previous_month(year: u16, month: u8) -> (u16, u8) {
    if month <= 1 {
        (year.saturating_sub(1), 12)
    } else {
        (year, month - 1)
    }
}

/// Whether a month's days fetched at `fetched` can still be used at `now`.
fn is_fresh(fetched: Instant, now: Instant) -> bool {
    now.saturating_duration_since(fetched) <= MONTH_FRESH_FOR
}

/// The recordings as seconds of `day` (a file running over midnight lies
/// partly below 0 or above a day).
fn spans_of(files: &[FileSpan], day: CivilTime) -> Vec<(f64, f64)> {
    files
        .iter()
        .map(|f| (seconds_of_day(timeline_of(f.start), day), seconds_of_day(timeline_of(f.end), day)))
        .collect()
}

/// Whether every recording ends by `at` (its end is exclusive): a seek there
/// finds nothing to open (the device thread's `file_for_time`).
fn all_end_by(files: &[FileSpan], at: CivilTime) -> bool {
    files.iter().all(|f| f.end <= at)
}

/// Group detection types that start together into one displayed incident.
/// Smart detection can trail motion by a second or two. Filtering happens
/// first so a Person-only view retains the camera's precise person timings.
fn timeline_events(events: &[RecordedEvent], filter: EventFilter, day: CivilTime) -> Vec<TimelineEvent> {
    const START_TOLERANCE: f64 = 2.0;
    let mut shown: Vec<_> = events.iter().filter(|e| filter.admits(e))
        .map(|e| TimelineEvent {
            start: seconds_of_day(timeline_of(e.start), day),
            end: seconds_of_day(timeline_of(e.end), day),
            label: event_label(&e.kinds),
            kinds: e.kinds.clone(),
        }).collect();
    shown.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut grouped: Vec<TimelineEvent> = Vec::new();
    for event in shown {
        if let Some(last) = grouped.last_mut().filter(|last| {
            // Compare against the group's original start, never a rolling
            // endpoint that could join a series of separate visits.
            event.start - last.start <= START_TOLERANCE && event.start < last.end
                && (event.start == last.start || !event.kinds.iter().any(|kind| last.kinds.contains(kind)))
        }) {
            last.end = last.end.max(event.end);
            for kind in event.kinds {
                if !last.kinds.contains(&kind) { last.kinds.push(kind); }
            }
            last.label = event_label(&last.kinds);
        } else {
            grouped.push(event);
        }
    }
    grouped
}

/// "Motion", "Animal, Person": an event's kinds as the user reads them,
/// each once.
fn event_label(kinds: &[String]) -> String {
    let mut labels: Vec<&str> = Vec::new();
    for kind in kinds {
        let label = kind_label(kind);
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    labels.join(", ")
}

/// Latest event with the normal lead-in; without events, the final minute
/// of the newest recording. Keep that position inside the one-hour view.
fn latest_start(files: &[FileSpan], events: &[RecordedEvent], filter: EventFilter, day: CivilTime) -> Option<(f64, f64)> {
    let spans: Vec<_> = spans_of(files, day).into_iter()
        .map(|(start, end)| (start.max(0.0), end.min(86_400.0)))
        .filter(|(start, end)| start < end).collect();
    let &(start, end) = spans.iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
    let at = timeline_events(events, filter, day).iter()
        .filter(|event| spans.iter().any(|&(a, b)| event.start < b && event.end > a))
        .map(|event| (event.start - 5.0).max(0.0))
        .max_by(f64::total_cmp)
        .unwrap_or((end - 60.0).max(start));
    let end = if end - at < 3540.0 { end.max(at + 60.0) } else { at + 60.0 };
    Some((at, end))
}

/// The starts of the events the filter admits, as seconds of `day`,
/// sorted, each once.
fn event_starts(events: &[RecordedEvent], filter: EventFilter, day: CivilTime) -> Vec<f64> {
    let mut starts: Vec<f64> =
        timeline_events(events, filter, day).iter().map(|e| e.start).collect();
    starts.sort_by(f64::total_cmp);
    starts.dedup();
    starts
}

/// The first of `starts` (sorted) more than `EVENT_JUMP_SLACK` after
/// `position`; with no position, the first of all.
fn next_event_start(starts: &[f64], position: Option<f64>) -> Option<f64> {
    let after = position.map_or(f64::NEG_INFINITY, |p| p + EVENT_JUMP_SLACK);
    starts.iter().copied().find(|&start| start > after)
}

/// The last of `starts` (sorted) more than `EVENT_JUMP_SLACK` before
/// `position`; with no position, the last of all.
fn previous_event_start(starts: &[f64], position: Option<f64>) -> Option<f64> {
    let before = position.map_or(f64::INFINITY, |p| p - EVENT_JUMP_SLACK);
    starts.iter().copied().rev().find(|&start| start < before)
}

/// `YYYY-MM-DD`.
fn date_text(day: CivilTime) -> String {
    format!("{:04}-{:02}-{:02}", day.year, day.month, day.day)
}

/// `YYYY-MM-DD hh:mm:ss`, device-local as given.
fn time_text(t: CivilTime) -> String {
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second)
}

/// "0.25×", "1×", "16×".
fn speed_label(speed: ReplaySpeed) -> String {
    format!("{}×", speed.factor())
}

fn speed_index(speed: ReplaySpeed) -> u32 {
    ReplaySpeed::ALL.iter().position(|s| *s == speed).unwrap_or(0) as u32
}

pub(crate) fn stream_index(stream: RecordStream) -> u32 {
    STREAMS.iter().position(|s| *s == stream).unwrap_or(0) as u32
}

/// "Main stream", "Sub stream".
pub(crate) fn stream_label(stream: RecordStream) -> &'static str {
    STREAM_LABELS[stream_index(stream) as usize]
}

fn filter_index(filter: EventFilter) -> u32 {
    EventFilter::ALL.iter().position(|f| *f == filter).unwrap_or(0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latest_playback_prefers_events_and_falls_back_to_recent_footage() {
        let day = t(19, 0, 0, 0);
        let files = [span(day, t(20, 0, 30, 0))];
        assert_eq!(latest_start(&files, &events(), EventFilter::All, day).unwrap().0, 40_042.0);
        assert_eq!(latest_start(&files, &[], EventFilter::All, day).unwrap().0, 86_340.0);
        assert!(latest_start(&[], &events(), EventFilter::All, day).is_none());
        let short = [span(t(19, 23, 59, 50), t(20, 0, 1, 0))];
        assert_eq!(latest_start(&short, &[], EventFilter::All, day).unwrap().0, 86_390.0);
    }

    #[test]
    #[ignore = "requires a display"]
    fn default_playback_waits_for_both_answers_and_respects_manual_seeks() {
        gtk4::init().unwrap();
        let page = PlaybackPage::new(Rc::new(VideoView::new()), Handlers {
            reconnect: Box::new(|_| {}),
            with_link: Box::new(|_, _| {}), names: Box::new(|_, _| (String::new(), String::new())),
            download_dir: Box::new(|| None), set_download_dir: Box::new(|_| {}),
        });
        page.shown.set(true);
        page.readiness.set(Readiness::Ready);
        page.device.replace(Some(("test".into(), 0)));
        let files = || Ok(vec![span(t(19, 0, 0, 0), t(19, 23, 59, 59))]);
        for events_first in [false, true] {
            page.choosing.set(Some(Choosing { year: 2026, month: 10, second: false }));
            page.month_known(2026, 10, &[18, 19]);
            assert!(page.auto_latest.get());
            if events_first { page.events_answer(Ok(events())); } else { page.day_answer(files()); }
            assert!(page.pending_seek.get().is_none());
            if events_first { page.day_answer(files()); } else { page.events_answer(Ok(events())); }
            assert_eq!(page.pending_seek.get().unwrap().seconds, 40_042.0);
            assert!(page.playing.get());
            assert!(!page.auto_latest.get());
            page.events_answer(Ok(vec![]));
            assert_eq!(page.pending_seek.get().unwrap().seconds, 40_042.0);
        }
        page.open_day(t(19, 0, 0, 0));
        page.auto_latest.set(true);
        page.seek_to(1000.0);
        page.day_answer(files());
        page.events_answer(Ok(events()));
        assert_eq!(page.pending_seek.get().unwrap().seconds, 1000.0);
        page.open_day(t(19, 0, 0, 0));
        page.auto_latest.set(true);
        page.day_answer(files());
        page.events_answer(Err("events unavailable".into()));
        assert_eq!(page.pending_seek.get().unwrap().seconds, 86_339.0);
        page.open_day(t(19, 0, 0, 0));
        page.day_answer(Ok(vec![span(t(19, 8, 30, 1), t(19, 8, 30, 25))]));
        page.events_answer(Ok(vec![event(t(19, 8, 30, 7), 10, &["people", "md"])]));
        let button = {
            let cards = page.cards.borrow();
            assert_eq!(cards.len(), 1);
            assert_eq!(cards[0].at, t(19, 8, 30, 7));
            assert_eq!(cards[0].start, 30_601.0);
            cards[0].button.clone()
        };
        button.emit_clicked();
        assert_eq!(page.pending_seek.get().unwrap().seconds, 30_601.0);
        let controllers = page.video.widget().observe_controllers();
        let click = (0..controllers.n_items()).filter_map(|i| controllers.item(i))
            .filter_map(|controller| controller.downcast::<gtk4::GestureClick>().ok())
            .find(|click| click.name().as_deref() == Some("playback-video-toggle")).unwrap();
        click.emit_by_name::<()>("released", &[&1i32, &100.0f64, &100.0f64]);
        assert!(!page.playing.get(), "clicking the playing video pauses it");
        click.emit_by_name::<()>("released", &[&1i32, &100.0f64, &100.0f64]);
        assert!(page.playing.get(), "clicking the paused video resumes it");
        click.emit_by_name::<()>("released", &[&2i32, &100.0f64, &100.0f64]);
        assert!(page.playing.get(), "a multi-click release does not toggle again");
        page.on_event("test", PlaybackEvent::Thumbnail {
            session: page.session.get(), revision: page.thumbnail_revision.get() - 1,
            at: t(19, 8, 30, 7), jpeg: None,
        });
        assert_eq!(page.cards.borrow()[0].placeholder.text(), "Loading preview…");
        page.filter_chosen(EventFilter::Animal);
        assert!(page.cards.borrow().is_empty());
        page.leave();
    }

    #[test]
    #[ignore = "requires a GTK display"]
    fn carousel_scrolls_and_requests_only_the_newest_visible_preview() {
        gtk4::init().unwrap();
        let reconnects = Rc::new(Cell::new(0));
        let retried = Rc::clone(&reconnects);
        let page = PlaybackPage::new(Rc::new(VideoView::new()), Handlers {
            reconnect: Box::new(move |_| retried.set(retried.get() + 1)),
            with_link: Box::new(|_, _| {}), names: Box::new(|_, _| (String::new(), String::new())),
            download_dir: Box::new(|| None), set_download_dir: Box::new(|_| {}),
        });
        page.shown.set(true);
        page.readiness.set(Readiness::Ready);
        page.device.replace(Some(("test".into(), 0)));
        let day = t(19, 0, 0, 0);
        page.day.set(Some(day));
        page.timeline.set_day(Some((day.year, day.month, day.day)));
        let clips: Vec<_> = (0..10).map(|i| span(t(19, 8, i, 0), t(19, 8, i, 30))).collect();
        page.files.replace(Some(Ok(clips.clone())));
        page.events_answer(Ok((0..10).map(|i| event(t(19, 8, i, 0), 10, &["md"])).collect()));
        page.load_visible_thumbnails(day);
        assert_eq!(page.thumbnails_pending.get(), 0, "unmapped cards are not visible");
        let window = gtk4::Window::builder().child(&page.root).default_width(1000).default_height(600).build();
        window.present();
        let context = glib::MainContext::default();
        for _ in 0..100 {
            while context.pending() { context.iteration(false); }
            if page.carousel.width() > 0 { break; }
            std::thread::sleep(Duration::from_millis(10));
        }
        page.root.allocate(1000, 700, -1, None);
        let carousel_height = page.carousel.height();
        assert!(carousel_height <= 180, "the carousel must not take the video's free space");
        assert!(!page.carousel.compute_expand(Orientation::Vertical));
        assert!(page.video.widget().height() > 300, "the empty video reserves the remaining space");
        let sample = gtk4::gdk_pixbuf::Pixbuf::new(gtk4::gdk_pixbuf::Colorspace::Rgb, false, 8, 4, 3).unwrap();
        page.video.widget().set_paintable(Some(&gtk4::gdk::Texture::for_pixbuf(&sample)));
        page.root.allocate(1000, 700, -1, None);
        assert_eq!(page.carousel.height(), carousel_height, "the first frame does not move the bottom panel");
        page.video.widget().set_paintable(None::<&gtk4::gdk::Paintable>);
        page.root.allocate(1000, 700, -1, None);
        assert_eq!(page.carousel.height(), carousel_height);
        page.carousel.allocate(600, 164, -1, None);
        let adj = page.carousel.hadjustment();
        adj.set_value(0.0);
        let newest_visible = page.cards.borrow().iter().rposition(|card| {
            let rect = card.button.allocation();
            visible_card(rect.x() as f64, rect.width() as f64, adj.value(), adj.page_size())
        }).unwrap();
        assert!(newest_visible < 9, "offscreen cards exist");
        page.load_visible_thumbnails(day);
        assert_eq!(page.thumbnails_pending.get(), 1);
        assert!(page.cards.borrow()[newest_visible].requested.get());
        assert_eq!(page.cards.borrow().iter().filter(|c| c.requested.get()).count(), 1);
        page.load_visible_thumbnails(day);
        assert_eq!(page.cards.borrow().iter().filter(|c| c.requested.get()).count(), 1,
            "only one request may run at a time");
        let at = page.cards.borrow()[newest_visible].at;
        page.on_event("test", PlaybackEvent::Thumbnail { session: page.session.get(),
            revision: page.thumbnail_revision.get(), at, jpeg: None });
        // Move the viewport before requesting again; old visible cards must not be queued.
        adj.set_value(adj.upper() - adj.page_size());
        page.load_visible_thumbnails(day);
        assert!(page.cards.borrow()[9].requested.get());
        assert_eq!(page.cards.borrow().iter().filter(|c| c.requested.get()).count(), 2);
        let controllers = page.carousel.observe_controllers();
        let scroll = (0..controllers.n_items()).filter_map(|i| controllers.item(i))
            .filter_map(|item| item.downcast::<gtk4::EventControllerScroll>().ok())
            .find(|controller| controller.name().as_deref() == Some("carousel-scroll")).unwrap();
        adj.set_value(100.0);
        assert!(scroll.emit_by_name::<bool>("scroll", &[&0.0_f64, &1.0_f64]));
        assert!(adj.value() > 100.0, "wheel down scrolls right");
        assert!(scroll.emit_by_name::<bool>("scroll", &[&0.0_f64, &-1.0_f64]));
        assert!((adj.value() - 100.0).abs() < 1e-6, "wheel up scrolls left");
        assert!(page.carousel_interaction.get().is_some());
        assert!(!scroll.emit_by_name::<bool>("scroll", &[&1.0_f64, &0.0_f64]),
            "horizontal scrolling stays native");
        scroll.emit_by_name::<bool>("scroll", &[&0.0_f64, &-1000.0_f64]);
        assert_eq!(adj.value(), adj.lower());
        scroll.emit_by_name::<bool>("scroll", &[&0.0_f64, &1000.0_f64]);
        assert_eq!(adj.value(), adj.upper() - adj.page_size());
        let drag = (0..controllers.n_items()).filter_map(|i| controllers.item(i))
            .filter_map(|item| item.downcast::<gtk4::GestureDrag>().ok())
            .find(|gesture| gesture.name().as_deref() == Some("carousel-drag")).unwrap();
        adj.set_value(100.0);
        drag.emit_by_name::<()>("drag-begin", &[&20.0_f64, &20.0_f64]);
        drag.emit_by_name::<()>("drag-update", &[&3.0_f64, &0.0_f64]);
        assert_eq!(adj.value(), 100.0, "a click does not scroll");
        drag.emit_by_name::<()>("drag-update", &[&40.0_f64, &0.0_f64]);
        assert_eq!(adj.value(), 60.0);
        drag.emit_by_name::<()>("drag-update", &[&0.0_f64, &0.0_f64]);
        assert_eq!(adj.value(), 100.0, "drag offsets are relative to the press");
        let preview = gtk4::gdk_pixbuf::Pixbuf::new(gtk4::gdk_pixbuf::Colorspace::Rgb, false, 8, 2, 2).unwrap();
        *page.cards.borrow()[0].preview.borrow_mut() = Some(preview.clone());
        page.timeline.show_recent_hour(30_000.0);
        let viewport = page.timeline.view_range();
        let card_before = page.cards.borrow()[0].button.clone();
        let revision = page.thumbnail_revision.get();
        page.device_lost("test", "connection lost");
        assert_eq!(page.cards.borrow().len(), 10, "disconnects retain the event cards");
        assert_eq!(page.cards.borrow()[0].preview.borrow().as_ref(), Some(&preview));
        assert!(page.cards.borrow()[0].button.is_sensitive());
        assert_eq!(page.thumbnails_pending.get(), 0);
        let button = page.cards.borrow()[0].button.clone();
        button.emit_clicked();
        assert_eq!(reconnects.get(), 1);
        assert_eq!(page.remembered.get().unwrap().position, Some(clips[0].start));
        assert!(page.remembered.get().unwrap().was_playing);
        let latest = page.cards.borrow()[9].button.clone();
        latest.emit_clicked();
        assert_eq!(reconnects.get(), 2);
        page.set_readiness("test", Readiness::Ready);
        assert_eq!(page.cards.borrow()[0].button, card_before, "reconnecting does not rebuild cards");
        assert_eq!(page.timeline.view_range(), viewport);
        assert_eq!(adj.value(), 100.0);
        // A newer click during the background index refresh supersedes the retry target.
        let during_refresh = page.cards.borrow()[5].button.clone();
        during_refresh.emit_clicked();
        let selected_start = clips[5].start;
        page.day_answer(Ok(clips));
        page.events_answer(Ok((0..10).map(|i| event(t(19, 8, i, 0), 10, &["md"])).collect()));
        assert_eq!(page.pending_seek.get().unwrap().at, selected_start, "reconnection plays the latest selection");
        assert_eq!(page.cards.borrow()[0].button, card_before, "unchanged refresh results retain widgets");
        assert_eq!(page.cards.borrow()[0].preview.borrow().as_ref(), Some(&preview));
        assert_eq!(page.thumbnail_revision.get(), revision);
        assert_eq!(page.timeline.view_range(), viewport);
        assert_eq!(adj.value(), 100.0);
        window.close();
        page.leave();
    }

    fn t(day: u8, h: u8, m: u8, s: u8) -> CivilTime {
        CivilTime::new(2026, 10, day, h, m, s)
    }

    fn span(start: CivilTime, end: CivilTime) -> FileSpan {
        FileSpan { start, end, encrypted: false }
    }

    /// A ready device with a day of recordings, playing.
    fn playing<'a>() -> Situation<'a> {
        Situation {
            device: true,
            lost: None,
            readiness: Readiness::Ready,
            choosing: false,
            day_note: None,
            day: true,
            files: Some(Ok(3)),
            phase: Some(PlayerPhase::Playing),
            picture: true,
            played_out: false,
            error: None,
            problem: None,
        }
    }

    #[test]
    fn the_message_follows_the_device_then_the_day_then_the_player() {
        let message = |s: &Situation| message_of(s);
        assert_eq!(message(&playing()), None);
        assert_eq!(message(&Situation { device: false, ..playing() }).as_deref(), Some("Select a device"));
        assert_eq!(
            message(&Situation { lost: Some("timed out"), readiness: Readiness::Connecting, ..playing() }).as_deref(),
            Some("Disconnected: timed out")
        );
        assert_eq!(message(&Situation { readiness: Readiness::Connecting, ..playing() }).as_deref(), Some("Connecting…"));
        assert_eq!(
            message(&Situation { readiness: Readiness::Channels, ..playing() }).as_deref(),
            Some("Waiting for the channel list…")
        );
        let no_day = Situation { day: false, files: None, phase: None, ..playing() };
        assert_eq!(message(&Situation { choosing: true, ..no_day }).as_deref(), Some("Searching…"));
        assert_eq!(
            message(&Situation { day_note: Some("No recordings in the last two months"), ..no_day }).as_deref(),
            Some("No recordings in the last two months")
        );
        assert_eq!(message(&no_day).as_deref(), Some("Choose a day"));
        assert_eq!(message(&Situation { files: None, phase: None, ..playing() }).as_deref(), Some("Searching…"));
        assert_eq!(
            message(&Situation { files: Some(Err("busy")), phase: None, ..playing() }).as_deref(),
            Some("Could not list the recordings: busy")
        );
        assert_eq!(
            message(&Situation { files: Some(Ok(0)), phase: None, ..playing() }).as_deref(),
            Some("No recordings on this day")
        );
    }

    #[test]
    fn the_message_over_the_picture_for_each_phase() {
        let message = |phase, picture, played_out| {
            message_of(&Situation { phase, picture, played_out, ..playing() })
        };
        let hint = Some("Click the timeline or press Play".to_string());
        assert_eq!(message(None, false, false), hint);
        assert_eq!(message(Some(PlayerPhase::Idle), false, false), hint);
        assert_eq!(message(Some(PlayerPhase::Opening), false, false), None);
        assert_eq!(message(Some(PlayerPhase::Playing), true, false), None);
        // Paused before anything was shown (a refused open, back after a
        // lost connection), or over the picture.
        assert_eq!(message(Some(PlayerPhase::Paused), false, false), hint);
        assert_eq!(message(Some(PlayerPhase::Paused), true, false), None);
        // The day's end shows once the picture has played out.
        assert_eq!(message(Some(PlayerPhase::Ended), true, false), None);
        assert_eq!(message(Some(PlayerPhase::Ended), true, true).as_deref(), Some("End of the day's recordings"));
        assert_eq!(message(Some(PlayerPhase::Failed), true, false).as_deref(), Some("The recording broke off"));
        let failed = Situation { phase: Some(PlayerPhase::Failed), error: Some("The recording broke off: reset"), ..playing() };
        assert_eq!(message_of(&failed).as_deref(), Some("The recording broke off: reset"));
    }

    #[test]
    fn a_picture_problem_shows_over_the_footage() {
        let problem = "No H.265 decoder on this system. Install one with: sudo apt install gstreamer1.0-libav";
        // Playing, paused, failed: the reason.
        for phase in [PlayerPhase::Playing, PlayerPhase::Paused, PlayerPhase::Opening, PlayerPhase::Failed] {
            let s = Situation { phase: Some(phase), problem: Some(problem), ..playing() };
            assert_eq!(message_of(&s).as_deref(), Some(problem), "{phase:?}");
        }
        let s = Situation { phase: Some(PlayerPhase::Paused), picture: false, problem: Some(problem), ..playing() };
        assert_eq!(message_of(&s).as_deref(), Some(problem));
        // The device, the connection, the readiness, the day and its
        // recordings still come first.
        let with = |s: Situation<'static>| message_of(&Situation { problem: Some(problem), ..s });
        assert_eq!(with(Situation { device: false, ..playing() }).as_deref(), Some("Select a device"));
        let lost = Situation { lost: Some("timed out"), ..playing() };
        assert_eq!(with(lost).as_deref(), Some("Disconnected: timed out"));
        assert_eq!(with(Situation { readiness: Readiness::Connecting, ..playing() }).as_deref(), Some("Connecting…"));
        let no_day = Situation { day: false, files: None, phase: None, ..playing() };
        assert_eq!(with(no_day).as_deref(), Some("Choose a day"));
        assert_eq!(
            with(Situation { files: Some(Ok(0)), phase: None, ..playing() }).as_deref(),
            Some("No recordings on this day")
        );
    }

    #[test]
    fn the_play_button_shows_pause_while_opening_or_playing() {
        assert!(plays(PlayerPhase::Opening));
        assert!(plays(PlayerPhase::Playing));
        for phase in [PlayerPhase::Idle, PlayerPhase::Paused, PlayerPhase::Ended, PlayerPhase::Failed] {
            assert!(!plays(phase), "{phase:?}");
        }
    }

    #[test]
    fn days_step_across_month_and_year_ends() {
        assert_eq!(day_after(CivilTime::new(2026, 10, 31, 14, 3, 27), 1), CivilTime::start_of_day(2026, 11, 1));
        assert_eq!(day_after(CivilTime::start_of_day(2026, 11, 1), -1), CivilTime::start_of_day(2026, 10, 31));
        assert_eq!(day_after(CivilTime::start_of_day(2026, 12, 31), 1), CivilTime::start_of_day(2027, 1, 1));
        assert_eq!(day_after(CivilTime::start_of_day(2027, 1, 1), -1), CivilTime::start_of_day(2026, 12, 31));
        assert_eq!(day_after(CivilTime::start_of_day(2028, 2, 28), 1), CivilTime::start_of_day(2028, 2, 29));
        assert_eq!(day_after(CivilTime::start_of_day(2026, 3, 1), -1), CivilTime::start_of_day(2026, 2, 28));
    }

    #[test]
    fn the_month_before_january_is_last_december() {
        assert_eq!(previous_month(2026, 1), (2025, 12));
        assert_eq!(previous_month(2026, 10), (2026, 9));
        assert_eq!(previous_month(2026, 12), (2026, 11));
    }

    #[test]
    fn the_default_day_is_the_latest_recorded_one() {
        assert_eq!(latest_day(2026, 10, &[3, 19, 7]), Some(CivilTime::start_of_day(2026, 10, 19)));
        assert_eq!(latest_day(2026, 10, &[]), None);
        // A day the month does not have is no day.
        assert_eq!(latest_day(2026, 2, &[30, 12]), Some(CivilTime::start_of_day(2026, 2, 12)));
        assert_eq!(latest_day(2026, 2, &[0, 31]), None);
    }

    #[test]
    fn calendar_dates_become_days_only_when_they_exist() {
        assert_eq!(day_of(2026, 10, 19), Some(CivilTime::start_of_day(2026, 10, 19)));
        assert_eq!(day_of(2026, 2, 29), None);
        assert_eq!(day_of(2026, 13, 1), None);
        assert_eq!(day_of(-1, 1, 1), None);
        assert_eq!(day_of(2026, 0, 1), None);
    }

    #[test]
    fn a_month_is_asked_for_again_after_a_minute() {
        let fetched = Instant::now();
        assert!(is_fresh(fetched, fetched));
        assert!(is_fresh(fetched, fetched + Duration::from_secs(60)));
        assert!(!is_fresh(fetched, fetched + Duration::from_secs(61)));
        // A clock that seems to go back counts as fresh.
        assert!(is_fresh(fetched + Duration::from_secs(5), fetched));
    }

    #[test]
    fn recordings_become_seconds_of_the_day_across_midnight() {
        let day = CivilTime::start_of_day(2026, 10, 19);
        let files = [
            span(t(18, 23, 50, 0), t(19, 0, 10, 0)),
            span(t(19, 14, 3, 27), t(19, 14, 10, 0)),
            span(t(19, 23, 55, 0), t(20, 0, 5, 30)),
        ];
        assert_eq!(
            spans_of(&files, day),
            vec![(-600.0, 600.0), (50_607.0, 51_000.0), (86_100.0, 86_730.0)]
        );
        // Any time of the day stands for that day.
        assert_eq!(spans_of(&files, t(19, 14, 0, 0)), spans_of(&files, day));
        assert!(spans_of(&[], day).is_empty());
    }

    #[test]
    fn a_seek_opens_nothing_only_once_every_recording_has_ended() {
        let files = [span(t(19, 10, 0, 0), t(19, 10, 5, 0)), span(t(19, 11, 0, 0), t(19, 11, 5, 0))];
        assert!(all_end_by(&files, t(19, 11, 5, 0)));
        assert!(all_end_by(&files, t(19, 12, 0, 0)));
        assert!(!all_end_by(&files, t(19, 11, 4, 59)));
        // In a gap or before the first file, the next file opens.
        assert!(!all_end_by(&files, t(19, 10, 30, 0)));
        assert!(!all_end_by(&files, t(19, 9, 0, 0)));
    }

    #[test]
    fn times_are_shown_as_the_device_gives_them() {
        assert_eq!(date_text(t(9, 0, 0, 0)), "2026-10-09");
        assert_eq!(time_text(t(19, 14, 3, 27)), "2026-10-19 14:03:27");
        assert_eq!(time_text(CivilTime::new(2026, 1, 2, 3, 4, 5)), "2026-01-02 03:04:05");
        // What the cursor timer shows of a sink position with a fraction.
        let position = timeline_of(t(19, 14, 3, 27)) + Duration::from_millis(848);
        assert_eq!(time_text(civil_of(position)), "2026-10-19 14:03:27");
        assert!((seconds_of_day(position, t(19, 0, 0, 0)) - 50_607.848).abs() < 1e-6);
    }

    fn event(start: CivilTime, seconds: i64, kinds: &[&str]) -> RecordedEvent {
        RecordedEvent { start, end: start.add_seconds(seconds), kinds: kinds.iter().map(|k| k.to_string()).collect() }
    }

    /// A Home Hub day: two kinds at one moment, motion, an animal later.
    fn events() -> Vec<RecordedEvent> {
        vec![
            event(t(19, 2, 11, 21), 34, &["dog_cat", "people"]),
            event(t(19, 2, 11, 21), 28, &["md"]),
            event(t(19, 3, 20, 0), 30, &["md"]),
            event(t(19, 11, 7, 27), 30, &["dog_cat"]),
        ]
    }

    #[test]
    fn the_filter_admits_the_kinds_it_names_and_nothing_else() {
        use reoling::protocol::bc::xml::{EVENT_SEARCH_ALARM_TYPES, EVENT_SEARCH_ALARM_TYPE_ITEMS};
        let motion = event(t(19, 1, 0, 0), 10, &["md"]);
        let both = event(t(19, 1, 0, 0), 10, &["dog_cat", "people"]);
        let car = event(t(19, 1, 0, 0), 10, &["vehicle"]);
        let alarm = event(t(19, 1, 0, 0), 10, &["io"]);
        assert!(EventFilter::All.admits(&motion) && EventFilter::All.admits(&both) && EventFilter::All.admits(&alarm));
        assert!(EventFilter::Motion.admits(&motion) && !EventFilter::Motion.admits(&both));
        // An alarm input, a legacy alarm or a video loss is no motion: under
        // "All events" only.
        assert!(EventFilter::ALL.iter().all(|f| f.admits(&alarm) == (*f == EventFilter::All)));
        assert!(EventFilter::Person.admits(&both) && EventFilter::Animal.admits(&both));
        assert!(!EventFilter::Vehicle.admits(&both) && EventFilter::Vehicle.admits(&car));
        for filter in [EventFilter::Package, EventFilter::Zone, EventFilter::Person, EventFilter::Animal] {
            assert!(!filter.admits(&motion), "{filter:?}");
        }
        // Every kind a filter names is one the event search asks the device
        // for (in its kind list or its item list; `package` is only in the
        // former), and no kind is under two filters.
        let asked: HashSet<&str> =
            EVENT_SEARCH_ALARM_TYPES.split(',').map(str::trim).chain(EVENT_SEARCH_ALARM_TYPE_ITEMS).collect();
        let mut seen = HashSet::new();
        for filter in EventFilter::ALL {
            for kind in filter.kinds().unwrap_or(&[]) {
                assert!(asked.contains(kind), "{filter:?} names {kind}, which is not asked for");
                assert!(seen.insert(*kind), "{kind} is under two filters");
            }
        }
        // The dropdown lists them as named, "All events" first.
        let labels: Vec<&str> = EventFilter::ALL.iter().map(|f| f.label()).collect();
        assert_eq!(labels, ["All events", "Any motion", "Person", "Vehicle", "Animal", "Package", "Line crossing / zone"]);
        for (index, filter) in EventFilter::ALL.iter().enumerate() {
            assert_eq!(filter_index(*filter) as usize, index);
        }
    }

    #[test]
    fn events_become_bars_of_the_day_named_by_their_kinds() {
        let day = CivilTime::start_of_day(2026, 10, 19);
        let all = timeline_events(&events(), EventFilter::All, day);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0], TimelineEvent { start: 7_881.0, end: 7_915.0, label: "Animal, Person, Motion".to_string(), kinds: vec!["dog_cat".into(), "people".into(), "md".into()] });
        assert_eq!((all[1].start, all[1].end, all[1].label.as_str()), (12_000.0, 12_030.0, "Motion"));
        let animals = timeline_events(&events(), EventFilter::Animal, day);
        assert_eq!(animals.iter().map(|e| e.start).collect::<Vec<_>>(), vec![7_881.0, 40_047.0]);
        assert!(timeline_events(&events(), EventFilter::Vehicle, day).is_empty());
        assert!(timeline_events(&[], EventFilter::All, day).is_empty());
        // A repeated name is given once; a kind the page does not know is
        // named as the device names it.
        let kinds = |kinds: &[&str]| kinds.iter().map(|k| k.to_string()).collect::<Vec<_>>();
        assert_eq!(event_label(&kinds(&["tamper", "md", "pir"])), "Tampering, Motion, PIR motion");
        assert_eq!(event_label(&kinds(&["md", "md"])), "Motion");
        assert_eq!(event_label(&kinds(&["newkind", "loss"])), "newkind, Video loss");
        assert_eq!(kind_label("crossline"), "Line crossing");
        assert_eq!(kind_label("nonmotorveh"), "Non-motor vehicle");
        // Every kind the event search asks for has a name of its own.
        use reoling::protocol::bc::xml::{EVENT_SEARCH_ALARM_TYPES, EVENT_SEARCH_ALARM_TYPE_ITEMS};
        for kind in EVENT_SEARCH_ALARM_TYPES.split(',').map(str::trim).chain(EVENT_SEARCH_ALARM_TYPE_ITEMS) {
            assert_ne!(kind_label(kind), kind, "{kind} would be shown as the device names it");
        }
    }

    #[test]
    fn coincident_detection_types_share_a_marker_but_keep_filtered_times() {
        let day = t(19, 0, 0, 0);
        // The doorbell reports motion first, then person one second later,
        // with a different ending. Supply them out of order too.
        let raw = vec![event(t(19, 7, 4, 28), 12, &["people"]),
            event(t(19, 7, 4, 27), 11, &["md"]),
            event(t(19, 7, 5, 25), 16, &["md"]),
            event(t(19, 7, 5, 26), 18, &["people"])];
        let grouped = timeline_events(&raw, EventFilter::All, day);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].label, "Motion, Person");
        assert_eq!(grouped[0].kinds, ["md", "people"]);
        assert_eq!(grouped[0].end - grouped[0].start, 13.0);
        assert_eq!(event_starts(&raw, EventFilter::All, day), grouped.iter().map(|e| e.start).collect::<Vec<_>>());
        let people = timeline_events(&raw, EventFilter::Person, day);
        assert_eq!(people.len(), 2);
        assert_eq!(people[0].start, grouped[0].start + 1.0);
        assert_eq!(people[0].end - people[0].start, 12.0);
        assert_eq!(people[0].kinds, ["people"]);
        let motion = timeline_events(&raw, EventFilter::Motion, day);
        assert_eq!(motion[0].end - motion[0].start, 11.0);
        assert_eq!(motion[0].kinds, ["md"]);
    }

    #[test]
    fn event_grouping_does_not_join_adjacent_or_chained_visits() {
        let day = t(19, 0, 0, 0);
        let group = |raw: Vec<RecordedEvent>| timeline_events(&raw, EventFilter::All, day);
        // Touching endpoints are not overlapping detections.
        assert_eq!(group(vec![event(day, 1, &["md"]), event(day.add_seconds(1), 1, &["people"])]).len(), 2);
        // A long motion window must not swallow later people.
        assert_eq!(group(vec![event(day, 100, &["md"]), event(day.add_seconds(10), 10, &["people"]),
            event(day.add_seconds(30), 10, &["people"])]).len(), 3);
        // Two distinct person detections remain distinct even within tolerance.
        assert_eq!(group(vec![event(day, 20, &["md"]), event(day.add_seconds(1), 1, &["people"]),
            event(day.add_seconds(2), 1, &["people"])]).len(), 2);
        // The two-second tolerance is anchored at the original start.
        assert_eq!(group(vec![event(day, 20, &["md"]), event(day.add_seconds(2), 10, &["people"]),
            event(day.add_seconds(4), 10, &["vehicle"])]).len(), 2);
    }

    #[test]
    fn event_jumps_go_to_the_nearest_start_either_way() {
        let day = CivilTime::start_of_day(2026, 10, 19);
        let starts = event_starts(&events(), EventFilter::All, day);
        assert_eq!(starts, vec![7_881.0, 12_000.0, 40_047.0], "two windows at one moment are one start");
        assert_eq!(event_starts(&events(), EventFilter::Motion, day), vec![7_881.0, 12_000.0]);
        assert_eq!(event_starts(&events(), EventFilter::Animal, day), vec![7_881.0, 40_047.0]);
        assert!(event_starts(&events(), EventFilter::Vehicle, day).is_empty());
        // Nothing on screen: the first, or the last.
        assert_eq!(next_event_start(&starts, None), Some(7_881.0));
        assert_eq!(previous_event_start(&starts, None), Some(40_047.0));
        // Forward: the one just played from (the device starts a little
        // before the seek time) is passed over.
        assert_eq!(next_event_start(&starts, Some(0.0)), Some(7_881.0));
        assert_eq!(next_event_start(&starts, Some(7_878.0)), Some(7_881.0));
        assert_eq!(next_event_start(&starts, Some(7_880.0)), Some(12_000.0));
        assert_eq!(next_event_start(&starts, Some(7_881.5)), Some(12_000.0));
        assert_eq!(next_event_start(&starts, Some(40_047.0)), None);
        // Back: to the start of the one playing, or to the one before.
        assert_eq!(previous_event_start(&starts, Some(40_047.0)), Some(12_000.0));
        assert_eq!(previous_event_start(&starts, Some(12_050.0)), Some(12_000.0));
        assert_eq!(previous_event_start(&starts, Some(12_001.0)), Some(7_881.0));
        assert_eq!(previous_event_start(&starts, Some(7_881.0)), None);
        assert_eq!(next_event_start(&[], Some(0.0)), None);
        assert_eq!(previous_event_start(&[], None), None);
    }

    #[test]
    fn the_download_row_reads_bytes_against_the_estimate() {
        assert_eq!(progress_of(0, None), ("0 B".to_string(), None));
        assert_eq!(progress_of(1_200_000, Some(0)), ("1.2 MB".to_string(), None), "an estimate of 0 is none");
        let (text, fraction) = progress_of(1_200_000, Some(3_400_000));
        assert_eq!(text, "1.2 MB of 3.4 MB · 35 %");
        assert!((fraction.unwrap() - 1_200_000.0 / 3_400_000.0).abs() < 1e-9);
        // Delivered beyond the estimate (it is only that): not full until
        // the file is saved.
        let (text, fraction) = progress_of(935_344, Some(918_014));
        assert_eq!(text, "935.3 KB of 918.0 KB · 99 %");
        assert_eq!(fraction, Some(0.99));
        let (text, fraction) = progress_of(900_000, Some(918_014));
        assert_eq!(text, "900.0 KB of 918.0 KB · 98 %");
        assert!((fraction.unwrap() - 900_000.0 / 918_014.0).abs() < 1e-9, "below the cap, as it is");
        let mut d = Download::new();
        assert_eq!(d.text(), "Starting the download…");
        assert!(d.running());
        d.name = "clip.mp4".to_string();
        d.phase = DownloadPhase::Running;
        assert_eq!(d.text(), "Downloading clip.mp4");
        d.phase = DownloadPhase::Cancelling;
        assert_eq!(d.text(), "Cancelling the download…");
        assert!(d.running());
        d.phase = DownloadPhase::Saved;
        assert_eq!(d.text(), "Saved clip.mp4");
        assert!(!d.running());
    }

    #[test]
    fn the_dropdowns_list_every_speed_and_both_streams() {
        let labels: Vec<String> = ReplaySpeed::ALL.iter().map(|s| speed_label(*s)).collect();
        assert_eq!(labels, ["0.25×", "0.5×", "1×", "2×", "4×", "8×", "16×"]);
        for (index, speed) in ReplaySpeed::ALL.iter().enumerate() {
            assert_eq!(speed_index(*speed) as usize, index);
        }
        assert_eq!(STREAMS[stream_index(RecordStream::Main) as usize], RecordStream::Main);
        assert_eq!(STREAMS[stream_index(RecordStream::Sub) as usize], RecordStream::Sub);
        // As on the live page: the main stream first, the sub stream picked.
        assert_eq!(STREAM_LABELS, ["Main stream", "Sub stream"]);
        assert_eq!(stream_index(RecordStream::Sub), 1);
        assert_eq!((stream_label(RecordStream::Main), stream_label(RecordStream::Sub)), ("Main stream", "Sub stream"));
    }
}

/// The clip label and duration always come from the recording, not the detection window.
fn clip_for_event(files: &[FileSpan], at: CivilTime) -> Option<&FileSpan> {
    files.iter().rev().find(|file| file.start <= at && at < file.end).filter(|file| !file.encrypted)
}

fn clip_duration(file: &FileSpan) -> String {
    let seconds = (file.end.to_epoch_seconds() - file.start.to_epoch_seconds()).max(0);
    if seconds >= 3600 { format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60) }
    else { format!("{:02}:{:02}", seconds / 60, seconds % 60) }
}

#[cfg(test)]
mod clip_tests {
    use super::*;
    #[test]
    fn preview_visibility_and_cover_fit_exclude_padding() {
        assert!(!visible_card(0.0, 200.0, 200.0, 600.0));
        assert!(!visible_card(800.0, 200.0, 200.0, 600.0));
        assert!(visible_card(790.0, 200.0, 200.0, 600.0));
        assert!(!visible_card(0.0, 0.0, 0.0, 600.0));
        let scale = cover_scale(200.0, 150.0, 240.0, 135.0);
        assert!(240.0 * scale >= 200.0 && 135.0 * scale >= 150.0);
        assert!((135.0 * scale - 150.0).abs() < 0.001);
    }

    #[test]
    fn clip_metadata_is_separate_from_event_time_and_handles_midnight() {
        let start = CivilTime::new(2026, 11, 3, 23, 59, 50);
        let file = FileSpan { start, end: start.add_seconds(24), encrypted: false };
        let files = [file];
        assert_eq!(clip_for_event(&files, start.add_seconds(6)), Some(&file));
        assert_eq!(clip_duration(&file), "00:24");
        assert_eq!(clip_for_event(&files, file.end), None);
        assert_eq!(clip_for_event(&files, start.add_seconds(-1)), None);
    }
}

fn visible_card(x: f64, width: f64, left: f64, viewport: f64) -> bool {
    width > 0.0 && viewport > 0.0 && x + width > left && x < left + viewport
}

fn cover_scale(width: f64, height: f64, image_width: f64, image_height: f64) -> f64 {
    (width / image_width).max(height / image_height)
}

fn install_carousel_drag(carousel: &gtk4::ScrolledWindow, interaction: &Rc<Cell<Option<Instant>>>) {
    let drag = gtk4::GestureDrag::new();
    drag.set_button(1);
    drag.set_name(Some("carousel-drag"));
    drag.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let origin = Rc::new(Cell::new(0.0));
    let dragging = Rc::new(Cell::new(false));
    let adjustment = carousel.hadjustment();
    let start = Rc::clone(&origin);
    let started = Rc::clone(&dragging);
    drag.connect_drag_begin(move |_, _, _| {
        started.set(false);
        start.set(adjustment.value());
    });
    let adjustment = carousel.hadjustment();
    let last = Rc::clone(interaction);
    drag.connect_drag_update(move |gesture, dx, _| {
        if dx.abs() < 8.0 && !dragging.get() { return; }
        dragging.set(true);
        // Claim only after movement so a stationary press still clicks its card.
        gesture.set_state(gtk4::EventSequenceState::Claimed);
        last.set(Some(Instant::now()));
        adjustment.set_value((origin.get() - dx).clamp(adjustment.lower(),
            (adjustment.upper() - adjustment.page_size()).max(adjustment.lower())));
    });
    carousel.add_controller(drag);
    let scroll = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::BOTH_AXES);
    scroll.set_name(Some("carousel-scroll"));
    scroll.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let last = Rc::clone(interaction);
    let adjustment = carousel.hadjustment();
    scroll.connect_scroll(move |_, dx, dy| {
        last.set(Some(Instant::now()));
        // Keep native horizontal scrolling; route vertical wheel motion along the cards.
        if dy == 0.0 || dx.abs() > dy.abs() {
            return glib::Propagation::Proceed;
        }
        let step = adjustment.page_size().powf(2.0 / 3.0);
        adjustment.set_value((adjustment.value() + dy * step).clamp(adjustment.lower(),
            (adjustment.upper() - adjustment.page_size()).max(adjustment.lower())));
        glib::Propagation::Stop
    });
    carousel.add_controller(scroll);
}
