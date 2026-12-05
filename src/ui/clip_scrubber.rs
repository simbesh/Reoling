//! A clip-sized seek bar over the video. Dragging previews a time locally;
//! only release sends a seek to the camera.
use gtk4::{gdk, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type SeekHandler = Box<dyn Fn(f64)>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipRange {
    pub start: f64,
    pub end: f64,
}

impl ClipRange {
    fn position(self, x: f64, width: f64) -> f64 {
        let fraction = ((x - 8.0) / (width - 16.0).max(1.0)).clamp(0.0, 1.0);
        self.start + fraction * (self.end - self.start)
    }

    fn seek(self, position: f64) -> f64 {
        // Device seeks use whole seconds, and the file's end is exclusive.
        position.clamp(self.start, (self.end - 1.0).max(self.start))
    }
}

pub struct ClipScrubber {
    root: gtk4::Box,
    area: gtk4::DrawingArea,
    time: gtk4::Label,
    clip: Cell<Option<ClipRange>>,
    position: Cell<f64>,
    drag: Cell<Option<(ClipRange, f64)>>,
    on_seek: RefCell<Option<SeekHandler>>,
}

impl ClipScrubber {
    pub fn new() -> Rc<Self> {
        let area = gtk4::DrawingArea::new();
        area.set_content_height(24);
        area.set_hexpand(true);
        area.set_focusable(true);
        area.set_cursor_from_name(Some("pointer"));
        area.set_tooltip_text(Some(
            "Seek within this clip. Left/Right: 1 second; Shift: 10 seconds.",
        ));
        let time = gtk4::Label::new(None);
        time.set_halign(gtk4::Align::End);
        time.add_css_class("numeric");
        time.set_margin_end(8);
        time.set_margin_bottom(4);
        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        root.add_css_class("osd");
        root.set_halign(gtk4::Align::Fill);
        root.set_valign(gtk4::Align::End);
        root.set_margin_start(12);
        root.set_margin_end(12);
        root.set_margin_bottom(8);
        root.append(&area);
        root.append(&time);
        root.set_visible(false);
        let this = Rc::new(Self {
            root,
            area,
            time,
            clip: Cell::new(None),
            position: Cell::new(0.0),
            drag: Cell::new(None),
            on_seek: RefCell::new(None),
        });
        let weak = Rc::downgrade(&this);
        this.area.set_draw_func(move |_, cr, width, height| {
            let Some(bar) = weak.upgrade() else { return };
            let Some(clip) = bar.clip.get() else { return };
            let length = (width as f64 - 16.0).max(1.0);
            let y = height as f64 / 2.0;
            let fraction =
                ((bar.position.get() - clip.start) / (clip.end - clip.start)).clamp(0.0, 1.0);
            cr.set_line_cap(gtk4::cairo::LineCap::Round);
            cr.set_line_width(4.0);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.35);
            cr.move_to(8.0, y);
            cr.line_to(8.0 + length, y);
            let _ = cr.stroke();
            cr.set_source_rgb(0.2, 0.52, 0.95);
            cr.move_to(8.0, y);
            cr.line_to(8.0 + length * fraction, y);
            let _ = cr.stroke();
            cr.arc(8.0 + length * fraction, y, 6.0, 0.0, std::f64::consts::TAU);
            let _ = cr.fill();
        });
        let drag = gtk4::GestureDrag::new();
        drag.set_button(1);
        let weak = Rc::downgrade(&this);
        drag.connect_drag_begin(move |gesture, x, _| {
            if let Some(bar) = weak.upgrade() {
                if let Some(clip) = bar.clip.get() {
                    bar.area.grab_focus();
                    bar.drag.set(Some((clip, x)));
                    bar.preview(clip.position(x, bar.area.width() as f64));
                    gesture.set_state(gtk4::EventSequenceState::Claimed);
                }
            }
        });
        let weak = Rc::downgrade(&this);
        drag.connect_drag_update(move |_, dx, _| {
            if let Some(bar) = weak.upgrade() {
                bar.drag_to(dx);
            }
        });
        let weak = Rc::downgrade(&this);
        drag.connect_drag_end(move |_, dx, _| {
            if let Some(bar) = weak.upgrade() {
                bar.drag_to(dx);
                if let Some((clip, _)) = bar.drag.take() {
                    bar.seek(clip.seek(bar.position.get()));
                }
            }
        });
        let weak = Rc::downgrade(&this);
        drag.connect_cancel(move |_, _| {
            if let Some(bar) = weak.upgrade() {
                bar.drag.set(None);
            }
        });
        this.area.add_controller(drag);
        let key = gtk4::EventControllerKey::new();
        let weak = Rc::downgrade(&this);
        key.connect_key_pressed(move |_, key, _, modifiers| {
            let Some(bar) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let Some(clip) = bar.clip.get() else {
                return glib::Propagation::Proceed;
            };
            let step = if modifiers.contains(gdk::ModifierType::SHIFT_MASK) {
                10.0
            } else {
                1.0
            };
            let target = match key {
                gdk::Key::Left => bar.position.get() - step,
                gdk::Key::Right => bar.position.get() + step,
                gdk::Key::Home => clip.start,
                gdk::Key::End => clip.end,
                _ => return glib::Propagation::Proceed,
            };
            bar.seek(clip.seek(target));
            glib::Propagation::Stop
        });
        this.area.add_controller(key);
        this
    }

    pub fn widget(&self) -> &gtk4::Box {
        &self.root
    }

    pub fn connect_seek(&self, f: impl Fn(f64) + 'static) {
        *self.on_seek.borrow_mut() = Some(Box::new(f));
    }

    pub fn update(&self, clip: Option<ClipRange>, position: f64) {
        let clip = clip.filter(|c| c.start.is_finite() && c.end.is_finite() && c.end > c.start);
        if clip.is_none() {
            self.drag.set(None);
        }
        if self.drag.get().is_some() {
            return;
        }
        self.clip.set(clip);
        self.root.set_visible(clip.is_some());
        if let Some(clip) = clip {
            self.preview(position.clamp(clip.start, clip.end));
        }
    }

    fn drag_to(&self, dx: f64) {
        if let Some((clip, origin)) = self.drag.get() {
            self.preview(clip.position(origin + dx, self.area.width() as f64));
        }
    }

    fn preview(&self, position: f64) {
        self.position.set(position);
        if let Some(clip) = self.clip.get() {
            self.time.set_text(&format!(
                "{} / {}",
                duration(position - clip.start),
                duration(clip.end - clip.start)
            ));
        }
        self.area.queue_draw();
    }

    fn seek(&self, position: f64) {
        self.preview(position);
        if let Some(f) = self.on_seek.borrow().as_ref() {
            f(position);
        }
    }
}

fn duration(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_range_is_the_clip_and_never_seeks_into_the_next_file() {
        let clip = ClipRange {
            start: 30601.0,
            end: 30656.0,
        };
        assert_eq!(clip.position(8.0, 1016.0), clip.start);
        assert_eq!(clip.position(508.0, 1016.0), clip.start + 27.5);
        assert_eq!(clip.position(1016.0, 1016.0), clip.end);
        assert_eq!(clip.seek(clip.end), clip.end - 1.0);
        assert_eq!(clip.seek(-10.0), clip.start);
        assert_eq!(duration(23.0), "0:23");
        assert_eq!(duration(55.0), "0:55");
        assert_eq!(duration(3661.0), "1:01:01");
    }

    #[test]
    #[ignore = "requires a GTK display"]
    fn drag_previews_time_and_seeks_once_on_release() {
        gtk4::init().unwrap();
        let bar = ClipScrubber::new();
        let clip = ClipRange {
            start: 100.0,
            end: 155.0,
        };
        bar.update(Some(clip), 123.0);
        assert_eq!(bar.time.text(), "0:23 / 0:55");
        bar.area.allocate(1016, 24, -1, None);
        let targets = Rc::new(RefCell::new(Vec::new()));
        let received = Rc::clone(&targets);
        bar.connect_seek(move |position| received.borrow_mut().push(position));
        let controllers = bar.area.observe_controllers();
        let drag = (0..controllers.n_items())
            .filter_map(|i| controllers.item(i))
            .find_map(|c| c.downcast::<gtk4::GestureDrag>().ok())
            .unwrap();
        drag.emit_by_name::<()>("drag-begin", &[&8.0_f64, &12.0_f64]);
        drag.emit_by_name::<()>("drag-update", &[&500.0_f64, &0.0_f64]);
        assert_eq!(bar.time.text(), "0:27 / 0:55");
        bar.update(
            Some(ClipRange {
                start: 200.0,
                end: 300.0,
            }),
            220.0,
        );
        assert_eq!(
            bar.clip.get(),
            Some(clip),
            "playback ticks do not move the range during a drag"
        );
        assert!(targets.borrow().is_empty());
        drag.emit_by_name::<()>("drag-end", &[&1000.0_f64, &0.0_f64]);
        assert_eq!(*targets.borrow(), vec![154.0]);
        drag.emit_by_name::<()>("drag-begin", &[&8.0_f64, &12.0_f64]);
        bar.update(None, 0.0);
        drag.emit_by_name::<()>("drag-end", &[&500.0_f64, &0.0_f64]);
        assert_eq!(targets.borrow().len(), 1, "a day change cancels the drag");
        assert!(!bar.root.is_visible());
    }
}
