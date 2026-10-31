//! Sidebar live alarms. Latest reports win across duplicate connections;
//! closing one source never revives an older report from another source.
use gtk4::{cairo, prelude::*, Box as GtkBox, DrawingArea, Orientation};
use reoling::{AlarmUpdate, Detection};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Control,
    Tile(u64),
}

#[derive(Clone, Copy)]
struct Signal {
    source: Source,
    active: bool,
    hold_until: Instant,
}

#[derive(Default)]
pub struct Alarms {
    devices: HashMap<String, HashMap<u8, [Option<Signal>; 5]>>,
}

impl Alarms {
    pub fn update(&mut self, key: &str, source: Source, updates: &[AlarmUpdate], now: Instant) {
        let channels = self.devices.entry(key.to_owned()).or_default();
        for update in updates {
            let signals = channels.entry(update.channel_id).or_insert([None; 5]);
            for (signal, active) in signals.iter_mut().zip(update.states) {
                let Some(active) = active else { continue };
                let hold_until = match *signal {
                    Some(old) if old.active || !active => old.hold_until,
                    _ if active => now + Duration::from_secs(2),
                    _ => now,
                };
                *signal = Some(Signal {
                    source,
                    active,
                    hold_until,
                });
            }
        }
    }

    pub fn clear_source(&mut self, key: &str, source: Source) {
        if let Some(channels) = self.devices.get_mut(key) {
            for signals in channels.values_mut() {
                for signal in signals {
                    if signal.is_some_and(|s| s.source == source) {
                        *signal = None;
                    }
                }
            }
        }
    }

    pub fn remove(&mut self, key: &str) {
        self.devices.remove(key);
    }

    pub fn retain_channels(&mut self, key: &str, channels: &[reoling::ChannelInfo]) {
        if let Some(states) = self.devices.get_mut(key) {
            states.retain(|id, _| channels.iter().any(|c| c.channel_id == *id && c.online));
        }
    }

    pub fn visible(&self, key: &str, channel: Option<u8>, now: Instant) -> [bool; 5] {
        let mut visible = [false; 5];
        if let Some(channels) = self.devices.get(key) {
            for (id, signals) in channels {
                if channel.is_some_and(|channel| channel != *id) {
                    continue;
                }
                for (show, signal) in visible.iter_mut().zip(signals) {
                    *show |= signal.is_some_and(|s| s.active || now < s.hold_until);
                }
            }
        }
        visible
    }
}

pub struct Icons {
    pub root: GtkBox,
    icons: Vec<DrawingArea>,
}

impl Icons {
    pub fn new() -> Self {
        let root = GtkBox::new(Orientation::Horizontal, 3);
        root.add_css_class("status-connected");
        root.set_valign(gtk4::Align::Center);
        let icons = Detection::ALL
            .into_iter()
            .map(|kind| {
                let icon = DrawingArea::new();
                icon.set_content_width(18);
                icon.set_content_height(18);
                let label = format!("{} detected", kind.label());
                icon.set_tooltip_text(Some(&label));
                icon.update_property(&[gtk4::accessible::Property::Label(&label)]);
                icon.set_draw_func(move |area, cr, width, height| {
                    let color = area.style_context().color();
                    cr.set_source_rgba(
                        color.red().into(),
                        color.green().into(),
                        color.blue().into(),
                        color.alpha().into(),
                    );
                    cr.scale(f64::from(width) / 24.0, f64::from(height) / 24.0);
                    draw(cr, kind);
                });
                icon.set_visible(false);
                root.append(&icon);
                icon
            })
            .collect();
        root.set_visible(false);
        Self { root, icons }
    }

    pub fn show(&self, states: [bool; 5]) {
        for (icon, visible) in self.icons.iter().zip(states) {
            icon.set_visible(visible);
        }
        self.root.set_visible(states.into_iter().any(|v| v));
    }
}

// Original drawings following Reolink's visual vocabulary: offset dots,
// runner, front of a car, paw and crying baby. Reference images:
// https://support.reolink.com/articles/22170873096729-Introduction-to-the-Icons-on-Reolink-App/
// https://support.reolink.com/articles/900000580243-Do-Reolink-Cameras-Support-Audio-Detection/
pub(super) fn draw_event(cr: &cairo::Context, kind: &str) {
    let detection = match kind {
        "md" | "pir" | "other" => Some(Detection::Motion),
        "people" => Some(Detection::Person),
        "vehicle" | "nonmotorveh" => Some(Detection::Vehicle),
        "dog_cat" => Some(Detection::Animal),
        "cry" => Some(Detection::Crying),
        _ => None,
    };
    if let Some(detection) = detection { draw(cr, detection); return; }
    cr.set_line_width(2.0);
    if kind == "package" {
        cr.rectangle(4.0, 5.0, 16.0, 15.0);
        cr.move_to(4.0, 10.0); cr.line_to(20.0, 10.0);
        cr.move_to(12.0, 5.0); cr.line_to(12.0, 13.0);
    } else {
        // Other detection types retain their exact names in the tooltip.
        cr.move_to(12.0, 3.0); cr.line_to(22.0, 21.0); cr.line_to(2.0, 21.0); cr.close_path();
        cr.move_to(12.0, 9.0); cr.line_to(12.0, 14.0);
        cr.move_to(12.0, 17.0); cr.line_to(12.0, 18.0);
    }
    let _ = cr.stroke();
}

fn draw(cr: &cairo::Context, kind: Detection) {
    let circle = |x, y, r| {
        cr.new_sub_path();
        cr.arc(x, y, r, 0.0, std::f64::consts::TAU);
    };
    let line = |points: &[(f64, f64)]| {
        cr.move_to(points[0].0, points[0].1);
        for &(x, y) in &points[1..] {
            cr.line_to(x, y);
        }
        let _ = cr.stroke();
    };
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    cr.set_line_width(2.2);
    match kind {
        Detection::Motion => {
            let _ = cr.save();
            cr.push_group();
            circle(8.5, 14.5, 6.5);
            let _ = cr.fill();
            let _ = cr.pop_group_to_source();
            let _ = cr.paint_with_alpha(0.35);
            let _ = cr.restore();
            circle(14.5, 9.5, 6.5);
            let _ = cr.fill();
        }
        Detection::Person => {
            circle(15.5, 3.5, 2.3);
            let _ = cr.fill();
            cr.set_line_width(3.0);
            line(&[
                (5.0, 10.0),
                (9.0, 6.5),
                (14.0, 8.0),
                (17.0, 11.5),
                (21.0, 11.5),
            ]);
            line(&[(13.0, 8.0), (10.0, 13.5), (15.5, 16.0), (16.0, 21.0)]);
            line(&[(10.0, 13.5), (7.0, 18.0), (2.5, 18.0)]);
        }
        Detection::Vehicle => {
            cr.move_to(4.0, 10.0);
            cr.line_to(6.0, 4.0);
            cr.line_to(18.0, 4.0);
            cr.line_to(20.0, 10.0);
            cr.close_path();
            let _ = cr.stroke();
            cr.rectangle(3.0, 10.0, 18.0, 8.0);
            let _ = cr.stroke();
            line(&[(5.0, 19.0), (5.0, 21.0)]);
            line(&[(19.0, 19.0), (19.0, 21.0)]);
            line(&[(6.0, 14.0), (8.0, 14.0)]);
            line(&[(16.0, 14.0), (18.0, 14.0)]);
        }
        Detection::Animal => {
            for (x, y, r) in [
                (4.0, 9.0, 2.3),
                (9.0, 5.0, 2.5),
                (15.0, 5.0, 2.5),
                (20.0, 9.0, 2.3),
            ] {
                circle(x, y, r);
            }
            let _ = cr.fill();
            cr.move_to(6.0, 15.0);
            cr.curve_to(9.0, 9.0, 15.0, 9.0, 18.0, 15.0);
            cr.curve_to(23.0, 23.0, 15.0, 21.0, 12.0, 20.0);
            cr.curve_to(9.0, 21.0, 1.0, 23.0, 6.0, 15.0);
            let _ = cr.fill();
        }
        Detection::Crying => {
            circle(12.0, 13.0, 8.0);
            let _ = cr.stroke();
            circle(2.5, 13.0, 1.5);
            circle(21.5, 13.0, 1.5);
            let _ = cr.fill();
            cr.move_to(10.0, 5.0);
            cr.curve_to(8.0, -1.0, 17.0, 1.0, 13.0, 5.0);
            let _ = cr.stroke();
            line(&[(7.0, 11.0), (9.0, 12.0)]);
            line(&[(15.0, 12.0), (17.0, 11.0)]);
            circle(12.0, 17.0, 2.1);
            let _ = cr.fill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn event(channel_id: u8, active: bool) -> AlarmUpdate {
        AlarmUpdate {
            channel_id,
            states: [Some(active); 5],
        }
    }

    #[test]
    fn holds_short_events_but_clears_a_lost_source_immediately() {
        let mut alarms = Alarms::default();
        let now = Instant::now();
        alarms.update("one", Source::Tile(1), &[event(2, true)], now);
        alarms.update(
            "one",
            Source::Tile(1),
            &[event(2, false)],
            now + Duration::from_millis(100),
        );
        assert_eq!(
            alarms.visible("one", Some(2), now + Duration::from_secs(1)),
            [true; 5]
        );
        assert_eq!(
            alarms.visible("one", Some(2), now + Duration::from_secs(2)),
            [false; 5]
        );
        alarms.update(
            "one",
            Source::Tile(1),
            &[event(2, true)],
            now + Duration::from_secs(3),
        );
        alarms.clear_source("one", Source::Tile(1));
        assert_eq!(
            alarms.visible("one", None, now + Duration::from_secs(3)),
            [false; 5]
        );
    }

    #[test]
    fn latest_state_wins_without_resurrecting_old_sources() {
        let mut alarms = Alarms::default();
        let now = Instant::now();
        alarms.update(
            "one",
            Source::Control,
            &[event(0, true), event(1, true)],
            now,
        );
        alarms.update(
            "one",
            Source::Tile(1),
            &[event(0, false)],
            now + Duration::from_secs(3),
        );
        assert_eq!(
            alarms.visible("one", Some(0), now + Duration::from_secs(3)),
            [false; 5]
        );
        assert_eq!(
            alarms.visible("one", Some(1), now + Duration::from_secs(3)),
            [true; 5]
        );
        alarms.clear_source("one", Source::Tile(1));
        assert_eq!(alarms.visible("one", Some(0), now), [false; 5]);
        alarms.update("one", Source::Tile(2), &[event(1, true)], now);
        alarms.clear_source("one", Source::Control);
        assert_eq!(
            alarms.visible("one", Some(1), now + Duration::from_secs(30)),
            [true; 5]
        );
        assert_eq!(alarms.visible("two", None, now), [false; 5]);
    }
}
