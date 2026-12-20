use std::cell::RefCell;
use std::rc::Rc;

use gtk4::accessible::{AccessibleExtManual, Property, State};
use gtk4::prelude::*;
use gtk4::{
    AccessibleRole, Align, Box as GtkBox, Button, GestureClick, Label, Orientation, ScrolledWindow,
    Widget,
};

use crate::ui::AppState;

pub fn label(text: &str, css: &[&str], wrap: bool) -> Label {
    let widget = Label::new(Some(text));
    widget.set_wrap(wrap);
    if wrap {
        // CJK runs have no spaces, so locale-dependent word wrapping would let
        // font fallback change an overlay card's minimum width.
        widget.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    }
    widget.set_xalign(0.0);
    widget.set_halign(Align::Start);
    for class in css {
        widget.add_css_class(class);
    }
    widget
}

pub fn title(text: &str) -> Label {
    label(text, &["overlay-title"], true)
}

pub fn section_title(text: &str) -> Label {
    label(text, &["section-title"], true)
}

pub fn body(text: &str) -> Label {
    label(text, &[], true)
}

pub fn secondary(text: &str) -> Label {
    label(text, &["secondary"], true)
}

pub fn message(text: &str, css: &str) -> Label {
    label(text, &[css], true)
}

pub fn badge(text: &str) -> Label {
    let widget = Label::new(Some(text));
    widget.add_css_class("badge");
    widget.set_xalign(0.5);
    widget.set_yalign(0.5);
    widget.set_halign(Align::Center);
    widget.set_valign(Align::Center);
    widget.set_size_request(17, 17);
    widget
}

pub fn vertical(spacing: i32) -> GtkBox {
    let container = GtkBox::new(Orientation::Vertical, spacing);
    container.set_halign(Align::Fill);
    container
}

pub fn horizontal(spacing: i32) -> GtkBox {
    let container = GtkBox::new(Orientation::Horizontal, spacing);
    container.set_valign(Align::Center);
    container
}

pub fn card(spacing: i32) -> GtkBox {
    let container = vertical(spacing);
    container.add_css_class("card");
    container
}

pub fn elevated(spacing: i32) -> GtkBox {
    let container = vertical(spacing);
    container.add_css_class("card-elevated");
    container
}

pub fn spacer() -> GtkBox {
    let container = GtkBox::new(Orientation::Horizontal, 0);
    container.set_hexpand(true);
    container
}

pub fn separator() -> GtkBox {
    let line = GtkBox::new(Orientation::Horizontal, 0);
    line.add_css_class("separator");
    line.set_margin_top(4);
    line.set_margin_bottom(4);
    line
}

pub fn margins<W: IsA<Widget>>(widget: &W, top: i32, bottom: i32, start: i32, end: i32) {
    widget.set_margin_top(top);
    widget.set_margin_bottom(bottom);
    widget.set_margin_start(start);
    widget.set_margin_end(end);
}

pub fn scroll(child: &impl IsA<Widget>, max_height: i32) -> ScrolledWindow {
    let scrolled = ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .min_content_height(0)
        .min_content_width(0)
        .max_content_height(max_height)
        .propagate_natural_height(true)
        // Keep the card at its declared width instead of inheriting the full
        // unwrapped natural width of its labels.
        .propagate_natural_width(false)
        .build();
    scrolled.set_child(Some(child));
    scrolled
}

pub fn set_a11y<W: IsA<Widget> + IsA<gtk4::Accessible>>(
    widget: &W,
    label: &str,
    description: &str,
) {
    let mut props = vec![Property::Label(label)];
    if !description.is_empty() {
        props.push(Property::Description(description));
    }
    widget.update_property(&props);
}

#[allow(clippy::too_many_arguments)]
pub fn wire_button<F>(
    state: &Rc<RefCell<AppState>>,
    button: &Button,
    label: &str,
    description: &str,
    focus_name: &str,
    css: &[&str],
    enabled: bool,
    disabled_reason: Option<&str>,
    on_click: F,
) where
    F: Fn(&mut AppState) + 'static,
{
    for class in css {
        button.add_css_class(class);
    }
    button.set_widget_name(&format!("focus:{focus_name}"));
    button.set_accessible_role(AccessibleRole::Button);
    let description = disabled_reason.unwrap_or(description);
    set_a11y(button, label, description);
    if !description.is_empty() {
        button.set_tooltip_text(Some(description));
    }
    if enabled {
        let state = state.clone();
        button.connect_clicked(move |_| {
            {
                let mut app = state.borrow_mut();
                on_click(&mut app);
            }
            crate::ui::queue_refresh(&state);
        });
    } else {
        button.set_sensitive(false);
        button.update_state(&[State::Disabled(true)]);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn button<F>(
    state: &Rc<RefCell<AppState>>,
    text: &str,
    a11y_label: &str,
    description: &str,
    focus_name: &str,
    css: &[&str],
    enabled: bool,
    disabled_reason: Option<&str>,
    on_click: F,
) -> Button
where
    F: Fn(&mut AppState) + 'static,
{
    let widget = Button::with_label(text);
    wire_button(
        state,
        &widget,
        a11y_label,
        description,
        focus_name,
        css,
        enabled,
        disabled_reason,
        on_click,
    );
    widget
}

#[allow(clippy::too_many_arguments)]
pub fn panel_button<F>(
    state: &Rc<RefCell<AppState>>,
    glyph: &str,
    sub: Option<&str>,
    a11y_label: &str,
    description: &str,
    focus_name: &str,
    css: &[&str],
    enabled: bool,
    disabled_reason: Option<&str>,
    on_click: F,
) -> Button
where
    F: Fn(&mut AppState) + 'static,
{
    let content = vertical(0);
    content.set_halign(Align::Center);
    content.set_valign(Align::Center);
    let glyph_label = label(glyph, &["panel-icon"], false);
    glyph_label.set_halign(Align::Center);
    content.append(&glyph_label);
    if let Some(sub) = sub.filter(|value| !value.is_empty()) {
        let sub_label = label(sub, &["panel-secondary"], false);
        sub_label.set_halign(Align::Center);
        content.append(&sub_label);
    }
    let widget = Button::new();
    widget.set_child(Some(&content));
    wire_button(
        state,
        &widget,
        a11y_label,
        description,
        focus_name,
        css,
        enabled,
        disabled_reason,
        on_click,
    );
    widget
}

pub fn on_right_click<F>(widget: &impl IsA<Widget>, state: &Rc<RefCell<AppState>>, on_right: F)
where
    F: Fn(&mut AppState) + 'static,
{
    let gesture = GestureClick::new();
    gesture.set_button(gtk4::gdk::BUTTON_SECONDARY);
    let state = state.clone();
    gesture.connect_pressed(move |_, _, _, _| {
        {
            let mut app = state.borrow_mut();
            on_right(&mut app);
        }
        crate::ui::queue_refresh(&state);
    });
    widget.add_controller(gesture);
}
