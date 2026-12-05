//! Speaker button with a slider revealed while hovered or keyboard-focused.
use gtk4::prelude::*;
use gtk4::{Box as GtkBox, Button, EventControllerFocus, EventControllerMotion, Orientation, Revealer, RevealerTransitionType, Scale};
use std::cell::Cell;
use std::rc::Rc;

pub fn new(initial: f64, on_change: impl Fn(f64) + 'static) -> GtkBox {
    let root = GtkBox::new(Orientation::Horizontal, 0);
    let slider = Scale::with_range(Orientation::Horizontal, 0.0, 1.0, 0.05);
    slider.set_draw_value(false);
    slider.set_width_request(110);
    slider.set_tooltip_text(Some("Volume"));
    slider.set_value(initial);
    let reveal = Revealer::builder()
        .transition_type(RevealerTransitionType::SlideLeft)
        .transition_duration(150)
        .child(&slider)
        .build();
    let speaker = Button::new();
    let previous = Rc::new(Cell::new(if initial > 0.0 { initial } else { 1.0 }));
    update_speaker(&speaker, initial);
    root.append(&reveal);
    root.append(&speaker);

    let weak_slider = slider.downgrade();
    let restore = previous.clone();
    speaker.connect_clicked(move |_| {
        if let Some(slider) = weak_slider.upgrade() {
            slider.set_value(if slider.value() > 0.0 { 0.0 } else { restore.get() });
        }
    });
    let weak_speaker = speaker.downgrade();
    slider.connect_value_changed(move |slider| {
        let value = slider.value();
        if value > 0.0 {
            previous.set(value);
        }
        if let Some(speaker) = weak_speaker.upgrade() {
            update_speaker(&speaker, value);
        }
        on_change(value);
    });

    // Keep the slider open while the pointer moves between it and the
    // speaker, and while a keyboard user adjusts it.
    let hovered = Rc::new(Cell::new(false));
    let focused = Rc::new(Cell::new(false));
    let motion = EventControllerMotion::new();
    let (hover, weak_reveal) = (hovered.clone(), reveal.downgrade());
    motion.connect_enter(move |_, _, _| {
        hover.set(true);
        if let Some(reveal) = weak_reveal.upgrade() {
            reveal.set_reveal_child(true);
        }
    });
    let (hover, focus, weak_reveal) = (hovered.clone(), focused.clone(), reveal.downgrade());
    motion.connect_leave(move |_| {
        hover.set(false);
        if let Some(reveal) = weak_reveal.upgrade() {
            reveal.set_reveal_child(focus.get());
        }
    });
    root.add_controller(motion);
    let focus = EventControllerFocus::new();
    let (state, weak_reveal) = (focused.clone(), reveal.downgrade());
    focus.connect_enter(move |_| {
        state.set(true);
        if let Some(reveal) = weak_reveal.upgrade() {
            reveal.set_reveal_child(true);
        }
    });
    let weak_reveal = reveal.downgrade();
    focus.connect_leave(move |_| {
        focused.set(false);
        if let Some(reveal) = weak_reveal.upgrade() {
            reveal.set_reveal_child(hovered.get());
        }
    });
    root.add_controller(focus);
    root
}

fn update_speaker(button: &Button, value: f64) {
    let icon = if value == 0.0 {
        "audio-volume-muted-symbolic"
    } else if value < 0.33 {
        "audio-volume-low-symbolic"
    } else if value < 0.67 {
        "audio-volume-medium-symbolic"
    } else {
        "audio-volume-high-symbolic"
    };
    button.set_icon_name(icon);
    button.set_tooltip_text(Some(if value == 0.0 { "Unmute" } else { "Mute" }));
}
